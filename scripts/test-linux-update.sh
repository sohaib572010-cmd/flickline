#!/usr/bin/env bash
# Updates an installed Flickline the way the app does. Run as root in a throwaway container.
#
#   test-linux-update.sh <old package> <new package> <signature> <test helper> <new version>
#
# The test helper is flickline-update-helper built with FLICKLINE_BUILD_INSTALLED_VERSION set to
# an old version, because releases before 1.1.0 have none.
set -euo pipefail
old=$(realpath "$1") new=$(realpath "$2") signature=$(cat "$3") helper=$4 version=$5

fail() { echo "FAILED: $*" >&2; exit 1; }
installed() {
  if [[ $new == *.rpm ]]; then rpm -q --qf '%{VERSION}' flickline; else dpkg-query -W -f '${Version}' flickline; fi
}
# Expects the helper to refuse with code 3 and to leave the installation alone.
refuses() {
  local what=$1 before code=0; shift
  before=$(installed)
  "$@" || code=$?
  [[ $code == 3 ]] || fail "$what: exit code $code"
  [[ $(installed) == "$before" ]] || fail "$what: changed the installation"
  echo "ok: refuses $what"
}

if [[ $new == *.rpm ]]; then
  dnf install -y -q --nogpgcheck --setopt=install_weak_deps=False "$old" polkit >/dev/null
else
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq
  apt-get install -y -qq --no-install-recommends "$old" pkexec polkitd >/dev/null 2>&1 \
    || apt-get install -y -qq --no-install-recommends "$old" policykit-1 >/dev/null
fi
echo "installed: $(installed)"
[[ $(installed) != "$version" ]] || fail "the old package is already $version"

tail -c +2 "$new" > /tmp/damaged
damaged() { "$helper" "$signature" < /tmp/damaged; }
refuses "a damaged package" damaged

"$helper" "$signature" < "$new" || fail "the update"
[[ $(installed) == "$version" ]] || fail "still $(installed)"
echo "ok: updated to $(installed)"

# What the new package brings for the next update.
now=/usr/libexec/flickline-update-helper
[[ $(stat -c '%a %U' $now) == "755 root" ]] || fail "helper: $(stat -c '%a %U' $now)"
[[ -x /usr/bin/flickline ]] || fail "no program"
again() { $now "$signature" < "$new"; }
refuses "a version that is not newer" again
if ldd /usr/bin/flickline | grep "not found"; then fail "missing libraries"; fi
grep -q "$now" /usr/share/polkit-1/actions/org.flickline.update.policy || fail "no polkit action"
echo "PASSED"
