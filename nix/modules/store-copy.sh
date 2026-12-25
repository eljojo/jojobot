# Keep checked copies of the store before a new build starts over it. The unit
# runs this before the server, so nothing has the store open.
#
#     store-copy.sh BUILD        with STATE_DIRECTORY set
#
# db/jojobot-build names the build that last started over the store, so the name
# travels with a copy. A copy is store-copies/TIME-SOURCE: the time it was made,
# then the build that last ran on it (`unnamed` when no name was written).
set -euo pipefail
# A dolt command leaves a child behind that writes into its DOLT_ROOT_PATH after
# the command has exited: into a copy that has since been renamed.
export DOLT_DISABLE_EVENT_FLUSH=1

build=$1
state=${STATE_DIRECTORY:?}
store=$state/db
copies=$state/store-copies
next=$copies/.new

say() { echo "store copy: $*" >&2; }
refuse() { say "REFUSED: $*"; exit 1; }
built_by() { if [ -f "$1/jojobot-build" ]; then cat "$1/jojobot-build"; fi; }
name_the_build() {
    printf '%s\n' "$build" >"$store/jojobot-build.new"
    mv "$store/jojobot-build.new" "$store/jojobot-build"
}

last=$(built_by "$store")
if [ "$last" = "$build" ]; then exit 0; fi

# An old build does not start on an upgraded store until a copy is put back.
shopt -s nullglob
for copy in "$copies"/*; do
    if [ "$(built_by "$copy")" = "$build" ]; then
        refuse "$copy was taken from this build, and $store was last used by another." \
            "Move $store aside, copy $copy to $store, and start again."
    fi
done

if [ ! -d "$store/jojobot/.dolt" ]; then
    mkdir -p "$store"
    name_the_build
    exit 0
fi

mkdir -p "$copies"
# A copy that was never finished is not a copy.
rm -rf "$next"
size=$(du -sk "$store" | cut -f1)
need=$((size + size / 10))
free=$(df -k --output=avail "$state" | tail -n 1)
if [ "$free" -lt "$need" ]; then
    refuse "no room for the copy: it needs $need KiB and $state has $((free)) KiB free"
fi

source=${last##*/}
copy=$copies/$(date -u +%Y%m%dT%H%M%S.%NZ)-${source:-unnamed}
say "copying $store ($size KiB) to $copy"
cp -a "$store" "$next"
# The dolt command line reads this file and goes to the server it names.
find "$next" -name sql-server.info -path '*/.dolt/*' -delete
if ! (cd "$next/jojobot" &&
    DOLT_ROOT_PATH="$next/dolt-home" dolt sql -q 'select count(*) from event_log' >/dev/null); then
    refuse "the copy at $next does not answer a query; the copies kept before are as they were"
fi
# The bytes reach the disk before the copy takes its final name, so a power cut
# cannot leave a copy with that name and bytes missing.
sync -f "$next"
mv "$next" "$copy"
name_the_build

# Keep the last two. The names start with the time, so they sort by age.
kept=("$copies"/*)
for ((i = 0; i < ${#kept[@]} - 2; i++)); do rm -rf "${kept[i]}"; done
say "kept $copy"
