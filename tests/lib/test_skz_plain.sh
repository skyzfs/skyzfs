#!/bin/bash
# Tests of tests/lib/skz-plain.sh (M4.5f10-rigs): the choice of
# encryption a rig gives `skyzfsd create --endpoint`, on made-up builds.
# No kernel is needed.
# Run: bash tests/lib/test_skz_plain.sh
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=tests/lib/skz-plain.sh
. "$HERE/skz-plain.sh"
if ! T=$(mktemp -d) || [ -z "$T" ] || [ ! -d "$T" ]; then echo "no temporary directory"; exit 2; fi
trap 'rm -rf "${T:?}"' EXIT
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}

# Made-up builds: one of M4.5f5 or later (its help offers
# --no-encryption), one from before it, one whose help fails with the
# option in its words, and one whose help fails with none. Each call
# leaves its words in T/calls.
fake() { # path, help text, help's exit status
    cat > "$1" <<EOF
#!/bin/bash
echo "\$*" >> "$T/calls"
if [ "\$1" = help ]; then printf '%s\n' "$2"; exit $3; fi
exit 2
EOF
    chmod +x "$1"
}
fake "$T/current" "  skyzfsd create --dir DIR --size BYTES [--endpoint URL --bucket BUCKET --volume NAME]
                 [--passphrase-file PATH | --generate-passphrase-file PATH | --no-encryption]" 0
fake "$T/older" "  skyzfsd create --dir DIR --size BYTES [--endpoint URL --bucket BUCKET --volume NAME]" 0
fake "$T/failing" "usage: ... --no-encryption" 2
fake "$T/broken" "" 1

got() { # build options... -> the words SKZ_PLAIN_CREATE holds
    : > "$T/calls"
    skz_plain_create "$@"
    echo "${SKZ_PLAIN_CREATE[*]:-none}"
}
is "a build that offers it is given --no-encryption" "$(got "$T/current")" --no-encryption
is "... asked of its help once" "$(got "$T/current" > /dev/null; cat "$T/calls")" help
is "... beside options with no choice" "$(got "$T/current" --cache-of-head --bound 4096)" --no-encryption
is "a build from before M4.5f5 is given nothing" "$(got "$T/older")" none
is "a help that fails is still read" "$(got "$T/failing")" --no-encryption
is "a help that says nothing gives nothing" "$(got "$T/broken")" none
is "a build that is not there gives nothing" "$(got "$T/missing")" none
for c in --no-encryption --passphrase-stdin "--passphrase-file p" --passphrase-file=p "--passphrase-env N" \
        --passphrase-env=N "--generate-passphrase-file p" --generate-passphrase-file=p; do
    # shellcheck disable=SC2086  # the choice and its value as two words
    is "options that give $c already are given nothing" "$(got "$T/current" --cache-of-head $c)" none
    # shellcheck disable=SC2086
    is "... and the help is not asked" "$(got "$T/current" $c > /dev/null; cat "$T/calls")" ""
done
# The array is set afresh at each call: an earlier choice is not kept.
skz_plain_create "$T/current"; skz_plain_create "$T/older"
is "each call sets it afresh" "${#SKZ_PLAIN_CREATE[@]}" 0
# Under set -u, an empty choice expands to no word.
set -- "${SKZ_PLAIN_CREATE[@]}"
is "an empty choice is no word under set -u" "$#" 0

if [ "$fails" != 0 ]; then echo "$fails failed"; exit 1; fi
echo "all passed"
