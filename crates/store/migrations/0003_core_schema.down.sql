-- The erasure role and btree_gist stay: the infrastructure and other schemas may rely on them.
DROP TABLE referral, refund, payment, pass, finding_evidence, finding, receivable, obligation, purpose, document, contract_term, contract, account, business, person_tax_profile, person, institution, currency;
