-- What the ledger stands on: people, their businesses, accounts and contracts, and what Sereno owes and charges them.
--
-- user_id leads every key between a user's tables, so those foreign keys cannot reach another user's row and one
-- user's rows sit together.
-- Amounts are integers in the currency's minor unit. `sealed` holds a row's sensitive fields (names, account
-- numbers), encrypted by the application with the user's key; the *_hmac columns stand in for values that must be
-- compared.

CREATE EXTENSION IF NOT EXISTS btree_gist;

CREATE TABLE currency (
  code text PRIMARY KEY CHECK (code ~ '^[A-Z]{3}$'),
  minor_unit_exponent smallint NOT NULL CHECK (minor_unit_exponent BETWEEN 0 AND 4),
  name text NOT NULL
);
-- ISO 4217: https://www.six-group.com/en/products-services/financial-information/data-standards.html
INSERT INTO currency (code, minor_unit_exponent, name) VALUES
  ('COP', 2, 'Peso colombiano'),
  ('USD', 2, 'Dólar estadounidense');

CREATE TABLE institution (
  code text PRIMARY KEY CHECK (code ~ '^[a-z0-9_]+$'),
  name text NOT NULL
);
INSERT INTO institution (code, name) VALUES
  ('bancolombia', 'Bancolombia'),
  ('daviplata', 'DaviPlata'),
  ('deel', 'Deel'),
  ('lulo', 'Lulo Bank'),
  ('nequi', 'Nequi'),
  ('nu', 'Nu'),
  ('wise', 'Wise');

CREATE TABLE person (
  user_id uuid PRIMARY KEY,
  country text NOT NULL DEFAULT 'CO' CHECK (country ~ '^[A-Z]{2}$'),
  locale text NOT NULL DEFAULT 'es-CO',
  time_zone text NOT NULL DEFAULT 'America/Bogota',
  -- A person's NIT is their cédula, so it is not a type of its own.
  document_type text CHECK (document_type IN ('cc', 'ce', 'ppt', 'passport')),
  document_number_hmac bytea CHECK (octet_length(document_number_hmac) = 32),
  -- Without the verification digit: DIAN's calendar goes by these.
  nit_last_two text CHECK (nit_last_two ~ '^[0-9]{2}$'),
  sealed bytea,
  created_at timestamptz NOT NULL DEFAULT now(),
  -- Different documents may share a number.
  UNIQUE (document_type, document_number_hmac),
  CHECK ((document_type IS NULL) = (document_number_hmac IS NULL))
);

-- Each profile applies from its day until the next one's.
CREATE TABLE person_tax_profile (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  valid_from date NOT NULL,
  tax_residence text NOT NULL CHECK (tax_residence ~ '^[A-Z]{2}$'),
  regime text NOT NULL CHECK (regime IN ('ordinary', 'simple')),
  vat_responsible boolean NOT NULL,
  ciiu_codes text[] NOT NULL DEFAULT '{}',
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, valid_from)
);

CREATE TABLE business (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  id uuid NOT NULL DEFAULT uuidv7(),
  kind text NOT NULL CHECK (kind IN ('retail', 'professional_services', 'ops_contracting', 'freelance_foreign', 'other')),
  ciiu text CHECK (ciiu ~ '^[0-9]{4}$'),
  issues_e_invoices boolean NOT NULL DEFAULT false,
  archived_on date,
  sealed bytea,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, id)
);

CREATE TABLE account (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  id uuid NOT NULL DEFAULT uuidv7(),
  subtype text NOT NULL,
  -- An unknown subtype has no kind, and NOT NULL rejects it.
  kind text NOT NULL GENERATED ALWAYS AS (
    CASE
      WHEN subtype IN ('bank_deposit', 'usd_wallet', 'cash', 'receivable', 'internal_transfer_clearing') THEN 'asset'
      WHEN subtype IN ('credit_card', 'payable') THEN 'liability'
      WHEN subtype IN ('opening_balance', 'unclassified', 'fx_trading') THEN 'equity'
      WHEN subtype IN ('fx_gain_loss', 'income_category') THEN 'income'
      WHEN subtype = 'expense_category' THEN 'expense'
      WHEN subtype IN ('purpose_envelope', 'unallocated') THEN 'memo'
    END
  ) VIRTUAL,
  currency text NOT NULL REFERENCES currency,
  -- NULL when the account is personal.
  business_id uuid,
  institution_code text REFERENCES institution,
  opened_on date NOT NULL,
  closed_on date CHECK (closed_on >= opened_on),
  sealed bytea,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, id),
  -- Let a foreign key require the account's currency or subtype.
  UNIQUE (user_id, id, currency),
  UNIQUE (user_id, id, subtype),
  CHECK (subtype <> 'usd_wallet' OR currency = 'USD'),
  FOREIGN KEY (user_id, business_id) REFERENCES business
);

CREATE TABLE contract (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  id uuid NOT NULL DEFAULT uuidv7(),
  business_id uuid NOT NULL,
  contracting_party_nit_hmac bytea CHECK (octet_length(contracting_party_nit_hmac) = 32),
  start_on date NOT NULL,
  -- The last day of the contract; NULL while it has no end.
  end_on date CHECK (end_on >= start_on),
  status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'suspended', 'ended')),
  sealed bytea,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, id),
  FOREIGN KEY (user_id, business_id) REFERENCES business
);

-- What the contract pays from a day until its next term or its end. An amendment (otrosí) is a new term.
CREATE TABLE contract_term (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  contract_id uuid NOT NULL,
  valid_from date NOT NULL,
  currency text NOT NULL REFERENCES currency,
  -- NULL when it is paid by deliverable.
  monthly_value_minor bigint CHECK (monthly_value_minor > 0),
  total_value_minor bigint CHECK (total_value_minor > 0),
  withholding_profile text NOT NULL CHECK (withholding_profile IN ('fees', 'services', 'art_383', 'none')),
  -- NULL without an occupational risk insurer (ARL).
  arl_risk_class smallint CHECK (arl_risk_class BETWEEN 1 AND 5),
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, contract_id, valid_from),
  FOREIGN KEY (user_id, contract_id) REFERENCES contract
);

CREATE TABLE document (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  id uuid NOT NULL DEFAULT uuidv7(),
  kind text NOT NULL CHECK (kind IN ('bank_statement', 'e_invoice', 'screenshot', 'voice_note', 'email_notification', 'exogenous_report')),
  object_key text NOT NULL UNIQUE,
  content_hmac bytea NOT NULL CHECK (octet_length(content_hmac) = 32),
  byte_size bigint NOT NULL CHECK (byte_size > 0),
  issuer_institution_code text REFERENCES institution,
  template_id text,
  template_version bigint,
  period daterange CHECK (NOT isempty(period)),
  reconciliation_status text NOT NULL DEFAULT 'pending' CHECK (reconciliation_status IN ('pending', 'reconciled', 'needs_review', 'rejected')),
  -- When the user deleted the file; what was read from it keeps its source.
  raw_deleted_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, id),
  UNIQUE (user_id, content_hmac)
);

CREATE TABLE purpose (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  id uuid NOT NULL DEFAULT uuidv7(),
  kind text NOT NULL CHECK (kind IN ('dian_tax', 'social_security', 'fixed_expenses', 'goal', 'free')),
  target_minor bigint CHECK (target_minor > 0),
  target_currency text REFERENCES currency,
  target_on date,
  envelope_account_id uuid NOT NULL,
  envelope_subtype text NOT NULL GENERATED ALWAYS AS ('purpose_envelope') STORED,
  status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'reached', 'archived')),
  sealed bytea,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, id),
  -- An envelope of its own, in the target's currency.
  UNIQUE (user_id, envelope_account_id),
  FOREIGN KEY (user_id, envelope_account_id, envelope_subtype) REFERENCES account (user_id, id, subtype),
  FOREIGN KEY (user_id, envelope_account_id, target_currency) REFERENCES account (user_id, id, currency),
  CHECK ((target_minor IS NULL) = (target_currency IS NULL))
);

CREATE TABLE obligation (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  id uuid NOT NULL DEFAULT uuidv7(),
  kind text NOT NULL CHECK (kind IN ('income_tax', 'social_security', 'vat', 'simple_regime', 'withholding')),
  period daterange NOT NULL CHECK (NOT isempty(period)),
  due_on date NOT NULL,
  estimated_minor bigint CHECK (estimated_minor >= 0),
  currency text NOT NULL DEFAULT 'COP' REFERENCES currency,
  status text NOT NULL DEFAULT 'upcoming' CHECK (status IN ('upcoming', 'provisioned', 'paid', 'overdue')),
  -- Version of the fiscal rules that produced it.
  rule_package text,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, id)
);

CREATE TABLE receivable (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  id uuid NOT NULL DEFAULT uuidv7(),
  business_id uuid,
  contract_id uuid,
  debtor_nit_hmac bytea CHECK (octet_length(debtor_nit_hmac) = 32),
  amount_minor bigint NOT NULL CHECK (amount_minor > 0),
  currency text NOT NULL REFERENCES currency,
  issued_on date NOT NULL,
  due_on date CHECK (due_on >= issued_on),
  status text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'partially_paid', 'paid', 'written_off')),
  sealed bytea,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, id),
  FOREIGN KEY (user_id, business_id) REFERENCES business,
  FOREIGN KEY (user_id, contract_id) REFERENCES contract,
  -- A contract already says whose business it is.
  CHECK (business_id IS NULL OR contract_id IS NULL)
);

CREATE TABLE finding (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  id uuid NOT NULL DEFAULT uuidv7(),
  detector text NOT NULL,
  estimated_minor bigint NOT NULL CHECK (estimated_minor >= 0),
  confirmed_minor bigint CHECK (confirmed_minor >= 0),
  currency text NOT NULL REFERENCES currency,
  status text NOT NULL DEFAULT 'estimated' CHECK (status IN ('estimated', 'confirmed', 'dismissed')),
  confirmed_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, id),
  CHECK (status <> 'confirmed' OR (confirmed_minor IS NOT NULL AND confirmed_at IS NOT NULL))
);

CREATE TABLE finding_evidence (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  finding_id uuid NOT NULL,
  kind text NOT NULL CHECK (kind IN ('transaction', 'document', 'calculation')),
  ref_id uuid NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, finding_id, kind, ref_id),
  FOREIGN KEY (user_id, finding_id) REFERENCES finding
);

CREATE TABLE pass (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  id uuid NOT NULL DEFAULT uuidv7(),
  plan text NOT NULL CHECK (plan IN ('monthly', 'annual', 'founder')),
  valid_during tstzrange NOT NULL CHECK (NOT isempty(valid_during)),
  status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'paused', 'expired', 'refunded')),
  paused_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, id),
  EXCLUDE USING gist (user_id WITH =, valid_during WITH &&) WHERE (status IN ('active', 'paused')),
  CHECK ((status = 'paused') = (paused_at IS NOT NULL))
);

CREATE TABLE payment (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  id uuid NOT NULL DEFAULT uuidv7(),
  -- NULL until the payment is approved and its pass exists.
  pass_id uuid,
  gateway text NOT NULL,
  gateway_reference text NOT NULL,
  amount_minor bigint NOT NULL CHECK (amount_minor > 0),
  currency text NOT NULL REFERENCES currency,
  status text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'approved', 'declined', 'refunded')),
  paid_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, id),
  UNIQUE (gateway, gateway_reference),
  FOREIGN KEY (user_id, pass_id) REFERENCES pass,
  CHECK ((status IN ('approved', 'refunded')) = (paid_at IS NOT NULL))
);

CREATE TABLE refund (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  id uuid NOT NULL DEFAULT uuidv7(),
  payment_id uuid NOT NULL,
  reason text NOT NULL CHECK (reason IN ('cycle_guarantee', 'found_money_guarantee', 'accuracy_guarantee', 'user_request')),
  -- In the payment's currency.
  amount_minor bigint NOT NULL CHECK (amount_minor > 0),
  status text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'executed', 'failed')),
  executed_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, id),
  FOREIGN KEY (user_id, payment_id) REFERENCES payment,
  CHECK ((status = 'executed') = (executed_at IS NOT NULL))
);

-- user_id is who referred; a person is referred once.
CREATE TABLE referral (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  id uuid NOT NULL DEFAULT uuidv7(),
  -- NULL once the referred person is erased.
  referred_user_id uuid UNIQUE REFERENCES person ON DELETE SET NULL,
  code text NOT NULL,
  status text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'credited', 'rejected_fraud')),
  credited_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, id),
  CHECK (user_id <> referred_user_id),
  CHECK ((status = 'credited') = (credited_at IS NOT NULL))
);

-- A session sees only the user it names in app.user_id, and naming none is an error, not an empty result.
-- Forced, so the tables' owner is held to it too.
DO $$
DECLARE
  user_table text;
BEGIN
  FOREACH user_table IN ARRAY ARRAY[
    'person', 'person_tax_profile', 'business', 'account', 'contract', 'contract_term', 'document', 'purpose',
    'obligation', 'receivable', 'finding', 'finding_evidence', 'pass', 'payment', 'refund', 'referral'
  ] LOOP
    EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', user_table);
    EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', user_table);
    EXECUTE format('CREATE POLICY own_rows ON %I USING (user_id = current_setting(''app.user_id'')::uuid)', user_table);
    EXECUTE format('GRANT SELECT, INSERT ON %I TO app_api, app_worker', user_table);
  END LOOP;
END
$$;

GRANT SELECT ON currency, institution TO app_api, app_worker;
-- What changes in a row's life or a person may have typed wrong; the rest is written once.
GRANT UPDATE (locale, time_zone, document_type, document_number_hmac, nit_last_two, sealed) ON person TO app_api, app_worker;
GRANT UPDATE (tax_residence, regime, vat_responsible, ciiu_codes) ON person_tax_profile TO app_api, app_worker;
GRANT UPDATE (kind, ciiu, issues_e_invoices, archived_on, sealed) ON business TO app_api, app_worker;
GRANT UPDATE (business_id, institution_code, opened_on, closed_on, sealed) ON account TO app_api, app_worker;
GRANT UPDATE (contracting_party_nit_hmac, start_on, end_on, status, sealed) ON contract TO app_api, app_worker;
GRANT UPDATE (currency, monthly_value_minor, total_value_minor, withholding_profile, arl_risk_class) ON contract_term TO app_api, app_worker;
GRANT UPDATE (issuer_institution_code, template_id, template_version, period, reconciliation_status, raw_deleted_at) ON document TO app_api, app_worker;
GRANT UPDATE (target_minor, target_currency, target_on, status, sealed) ON purpose TO app_api, app_worker;
GRANT UPDATE (due_on, estimated_minor, status, rule_package) ON obligation TO app_api, app_worker;
GRANT UPDATE (debtor_nit_hmac, amount_minor, issued_on, due_on, status, sealed) ON receivable TO app_api, app_worker;
GRANT UPDATE (status, confirmed_minor, confirmed_at) ON finding TO app_api, app_worker;
GRANT UPDATE (valid_during, status, paused_at) ON pass TO app_api, app_worker;
GRANT UPDATE (pass_id, status, paid_at) ON payment TO app_api, app_worker;
GRANT UPDATE (status, executed_at) ON refund TO app_api, app_worker;
GRANT UPDATE (status, credited_at) ON referral TO app_api, app_worker;

-- Erases a person's data at their request; the rest of their rows go with the person.
-- On RDS the database bootstrap creates it as an IAM login user; elsewhere it only carries the grants.
DO $$
BEGIN
  IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'erasure') THEN
    CREATE ROLE erasure NOLOGIN;
  END IF;
END
$$;
GRANT SELECT (user_id), DELETE ON person TO erasure;
