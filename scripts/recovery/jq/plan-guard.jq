# Judges a saved plan of the recovery root (`terraform show -json <plan>`) before region-drill.sh applies it.
# Arguments: --arg mode apply|destroy, and --arg/--rawfile state with `terraform state list` (destroy only).
#   apply: a recovery stack is only ever created, imported or updated in place; any delete or replace fails.
#   destroy: the plan deletes exactly the managed resources of the recovery state, and does nothing else.
# Outputs {passed, mode, failures} when the plan passes; otherwise halts with that report on stderr and exit 1.

def changes: [.resource_changes[]? | select(.mode == "managed")];
def acts: .change.actions | join("/");
# A data source's address: data.<type>.<name>, possibly inside modules.
def managed_address: test("^(module\\.[^.\\[]+(\\[[^]]*\\])?\\.)*data\\.") | not;

$ARGS.named.mode as $mode
| changes as $changes
| (if $mode == "apply" then
    [$changes[] | select(.change.actions - ["no-op", "create", "update"] != []) | "\(.address) would be \(acts)"]
  elif $mode == "destroy" then
    ($ARGS.named.state // "" | split("\n") | map(select(. != "" and managed_address))) as $state
    | [$changes[] | select(.change.actions == ["delete"]) | .address] as $deleted
    | [
        ($changes[] | select(.change.actions != ["delete"]) | "\(.address) would be \(acts), not deleted"),
        (($deleted - $state)[] | "\(.) is not in the recovery state"),
        (($state - $deleted)[] | "\(.) is in the recovery state but the plan does not delete it")
      ]
  else
    ["unknown mode \($mode)"]
  end) as $failures
| {passed: ($failures == []), mode: $mode, failures: $failures}
| if .passed then . else halt_error(1) end
