#!/bin/sh
set -eu

prefix=${1:?usage: install-protoc.sh INSTALL_PREFIX}
version=32.0

case "$(uname -s):$(uname -m)" in
    Linux:x86_64) archive=linux-x86_64; sha256=7ca037bfe5e5cabd4255ccd21dd265f79eb82d3c010117994f5dc81d2140ee88 ;;
    Linux:aarch64) archive=linux-aarch_64; sha256=56af3fc2e43a0230802e6fadb621d890ba506c5c17a1ae1070f685fe79ba12d0 ;;
    *) echo "Unsupported protoc build host: $(uname -s) $(uname -m)" >&2; exit 1 ;;
esac

zip_path=$(mktemp)
trap 'rm -f "$zip_path"' EXIT
curl -fsSL "https://github.com/protocolbuffers/protobuf/releases/download/v$version/protoc-$version-$archive.zip" -o "$zip_path"
echo "$sha256  $zip_path" | sha256sum -c -
mkdir -p "$prefix"
unzip -oq "$zip_path" 'bin/protoc' 'include/*' -d "$prefix"
"$prefix/bin/protoc" --version
