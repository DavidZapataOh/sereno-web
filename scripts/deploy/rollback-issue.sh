#!/usr/bin/env bash
# The body of the issue rollback-web.yml opens when it rolled the web's production back: the alert, the
# deployment rolled back and the one serving now, and how production deploys resume. A rollback turns off
# Vercel's auto-assignment of production domains, so pushes to main build but no longer go live until a
# deployment is promoted (https://vercel.com/docs/instant-rollback#undo-a-rollback).
# The alert's link and start come from the dispatch payload: anything but an https link or an RFC 3339 time
# reads "unknown". Prints Markdown; exits 2 on bad arguments.
# Usage: rollback-issue.sh <alert-url> <fired-at> <serving-deployment> <rolled-back-deployment>
set -euo pipefail

[ $# -eq 4 ] || { echo "usage: $(basename "$0") <alert-url> <fired-at> <serving-deployment> <rolled-back-deployment>" >&2; exit 2; }
[[ "$3" =~ ^dpl_[A-Za-z0-9]+$ ]] && [[ "$4" =~ ^dpl_[A-Za-z0-9]+$ ]] || { echo "deployments are Vercel deployment ids" >&2; exit 2; }

alert=unknown fired=unknown
[[ "$1" =~ ^https://[A-Za-z0-9.-]+(:[0-9]+)?(/[A-Za-z0-9._~%/?=\&:+-]*)?$ ]] && alert="$1"
[[ "$2" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}(\.[0-9]+)?(Z|[+-][0-9]{2}:[0-9]{2})$ ]] && fired="$2"

cat <<EOF
The web's availability SLO burned its error budget fast in prod, right after a deploy, so production was rolled back with Vercel's Instant Rollback.

- Alert: $alert (fired $fired)
- Rolled back: \`$4\`
- Now serving: \`$3\`

Production deploys are paused: the rollback turned off the auto-assignment of production domains, so pushes to \`main\` still build but do not go live. Once the fix is merged and its production deployment has passed its Deployment Checks, promote it, which serves it and turns auto-assignment back on:

\`\`\`sh
vercel promote <url of the fixed deployment> --scope <team>
\`\`\`

The project's **Manage** button on the production deployment tile does the same. Close this issue then.
EOF
