# shellcheck shell=bash
# The choice of encryption that a rig or the benchmark gives
# `skyzfsd create --endpoint` and the agent's restore, browse and rebase
# (M4.5f10-rigs). Sourced by the scripts
# that make a volume in object storage: tests/kernel/cut-record.sh (and
# the courses it sources), eff-record.sh, powercut-rig.sh, m39-pilot.sh
# (and its courses), m39-restore.sh and tests/bench/topology-bench.sh.
#
# Since M4.5f5 `create --endpoint` takes one choice of encryption, and
# with none it makes a plain volume and warns; step f10 makes a create
# with none exit 2. Every rig runs plain volumes, so each create with
# `--endpoint` is given `--no-encryption`. A build from before M4.5f5 (a
# `daemon_ref` or `TB_SKYZFSD_REF` of an older commit) has no such
# option and refuses it as unknown, so it is given only where the
# build's help offers it: such a build is served plain as it always was.
#
# skz_plain_create SKYZFSD [OPTION...]: SKZ_PLAIN_CREATE is
# (--no-encryption) where the OPTIONs the caller already gives the
# create hold no choice of their own (`--no-encryption`, a passphrase
# source, `--generate-passphrase-file`: an entry's or a dispatch's
# create arguments may) and that build's help names `--no-encryption`;
# else it is empty. A help that fails or says nothing leaves it empty: a
# build of f10 or later then refuses the create (exit 2), which the
# caller reports as it reports any failed create. Call it right before
# the create, and put "${SKZ_PLAIN_CREATE[@]}" on the create's command
# line: tests/lib/encryption_choice_guard.py takes that word as the
# choice.

# shellcheck disable=SC2034  # SKZ_PLAIN_CREATE is read by the callers
skz_plain_create() {
    local build=$1 help o
    shift
    SKZ_PLAIN_CREATE=()
    for o in "$@"; do
        case $o in
            --no-encryption|--passphrase-stdin|--passphrase-file|--passphrase-file=*|--passphrase-env|--passphrase-env=*|--generate-passphrase-file|--generate-passphrase-file=*)
                return 0 ;;
        esac
    done
    # The help is read whole, not piped into grep -q: a reader that ends
    # early can fail the writer with SIGPIPE under pipefail.
    help=$(timeout 30 "$build" help 2>&1) || true
    [[ $help != *--no-encryption* ]] || SKZ_PLAIN_CREATE=(--no-encryption)
}

# The same for the agent's `restore`, `browse` and `rebase` (M4.5f9),
# which f10 refuses with neither `--plain` nor a passphrase source.
# `--plain` gives no `skyzfsd` child any option: a plain volume, as with
# neither (crates/skyzfs-agent/src/keys.rs); rebase's dry run adds the
# word to the command it prints. An agent from before M4.5f9 (the
# restore rig's `agent_ref`) has no such option and refuses it, so it is
# given only where the agent's help names `--plain`.
#
# skz_plain_agent AGENT [OPTION...]: SKZ_PLAIN_AGENT is (--plain) where
# the OPTIONs hold no choice of their own (`--plain`, a passphrase
# source, `--recovery-key-file`) and AGENT's help names `--plain`; else
# it is empty. Put "${SKZ_PLAIN_AGENT[@]}" on the agent's command line.

# shellcheck disable=SC2034  # SKZ_PLAIN_AGENT is read by the callers
skz_plain_agent() {
    local agent=$1 help o
    shift
    SKZ_PLAIN_AGENT=()
    for o in "$@"; do
        case $o in
            --plain|--passphrase-stdin|--passphrase-file|--passphrase-file=*|--passphrase-env|--passphrase-env=*|--recovery-key-file|--recovery-key-file=*)
                return 0 ;;
        esac
    done
    help=$(timeout 30 "$agent" help 2>&1) || true
    [[ $help != *--plain* ]] || SKZ_PLAIN_AGENT=(--plain)
}
