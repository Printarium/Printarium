#!/usr/bin/env bash
# Build from the tested archive. Only a disposable runner installs it.
set -euo pipefail
version=$1
target=$2
name="printarium-$version-$target"
out="$PWD/build/dist/$name"
case "$(uname -sm):$target" in
  "Linux x86_64:x86_64-unknown-linux-gnu") prefix=/usr ;;
  "Darwin arm64:aarch64-apple-darwin"|"Darwin x86_64:x86_64-apple-darwin") prefix=/usr/local ;;
  *) echo "Expected a native builder for $target" >&2; exit 1 ;;
esac

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
root="$tmp/root"
exe="$prefix/bin/prtm"
data="$prefix/share/printarium"
tar -xzf "$out.tar.gz" -C "$tmp"
mkdir -p "$root$prefix/bin" "$root$prefix/share"
mv "$tmp/$name/prtm" "$root$exe"
mv "$tmp/$name" "$root$data"

if [[ $prefix == /usr/local ]]; then
    receipt=org.printarium.prtm
    arch=$(uname -m)
    lipo "$root$exe" -verify_arch "$arch"
    pkgbuild --root "$root$prefix" --install-location "$prefix" --identifier "$receipt" \
        --version "$version" "$tmp/prtm.pkg"
    plutil -create xml1 "$tmp/requirements.plist"
    plutil -insert arch -json "[\"$arch\"]" "$tmp/requirements.plist"
    productbuild --product "$tmp/requirements.plist" --package "$tmp/prtm.pkg" "$out.pkg"
else
    mkdir "$root/DEBIAN"
    cat > "$root/DEBIAN/control" <<EOF
Package: printarium
Version: $version
Architecture: amd64
Maintainer: Printarium
Section: graphics
Priority: optional
Depends: libc6 (>= 2.35), libgcc-s1
Description: Printarium compiler for paper designs and prepress files
EOF
    dpkg-deb --build --root-owner-group "$root" "$out.deb"
fi

[[ ${GITHUB_ACTIONS:-} == true ]] || exit 0
[[ ${RUNNER_ENVIRONMENT:-} == github-hosted ]]
[[ ! -e $exe && ! -L $exe && ! -e $data && ! -L $data ]]
if [[ $prefix == /usr/local ]]; then
    if pkgutil --pkg-info "$receipt" >/dev/null 2>&1; then exit 1; fi
    sudo installer -pkg "$out.pkg" -target /
    pkgutil --pkg-info "$receipt"
else
    if dpkg-query -s printarium >/dev/null 2>&1; then exit 1; fi
    sudo dpkg -i "$out.deb"
fi

[[ $(command -v prtm) == "$exe" ]]
cmp "$root$exe" "$exe"
diff -r "$root$data" "$data"
python scripts/smoke.py "$exe"

if [[ $prefix == /usr/local ]]; then
    sudo rm /usr/local/bin/prtm
    sudo rm -r /usr/local/share/printarium
    sudo pkgutil --forget "$receipt"
else
    sudo dpkg --purge printarium
fi
[[ ! -e $exe && ! -e $data ]]
echo "Verified install and removal of $name"
