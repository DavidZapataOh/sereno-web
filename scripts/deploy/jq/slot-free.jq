# Whether a worker slot may take a new version, from `temporal worker deployment describe-version -o json` of
# the version the slot runs. Named argument polling: false when the slot's worker is stopped (disabled), so
# the version gets no pollers from it; true by default. Outputs true when the version is drained or was never
# current or ramping (inactive), or when nothing polls it any more and it is only draining; false while it is
# current or ramping, or draining with its worker still serving its pinned workflows.
# https://docs.temporal.io/production-deployment/worker-deployments/worker-versioning
(.status // "" | ascii_downcase) as $status
| (if $ARGS.named | has("polling") then $ARGS.named.polling else true end) as $polling
| $status == "drained" or $status == "inactive" or ($status == "draining" and $polling == false)
