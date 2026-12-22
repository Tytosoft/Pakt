#!/usr/bin/env bash
# Supply-chain check and signed release. Runs on Linux and on Windows in Git Bash or WSL;
# all tools (cargo-deny, cargo-cyclonedx, Trivy, cosign, Python) come as containers.
#   tools/supply-chain.sh --quick   only check dependencies (cargo-deny) and generate the bill of materials (SBOM)
#   tools/supply-chain.sh             (Docker only) additionally build the production image, scan for vulnerabilities (Trivy),
#                                     save it as a file, form checksums and sign with cosign
#   tools/supply-chain.sh --registry ghcr.io/example/pakt
#                                     additionally push the images pakt and pakt-backup to the registry and
#                                     sign them there (docker login first; for cosign set REGISTRY_USER and
#                                     REGISTRY_PASSWORD if the registry requires a login)
#   tools/supply-chain.sh --platforms linux/amd64
#                                     build only these architectures (default: linux/amd64,linux/arm64). For a
#                                     foreign architecture Docker needs emulation via QEMU (docs/releases.md)
#   tools/supply-chain.sh --feed release/1.0.0/update.json
#                                     takes over versions from the previous update feed that are not in the
#                                     CHANGELOG here (needed for security updates of an older series)
# PAKT_FEED_URL=https://.../update.json presets PAKT_UPDATE_FEED in the installation package (update notice at the operator).
# Downloads are files of the GitHub release. The loader pakt-installer.sh is always built and fetches everything from
# GITHUB_RELEASE_URL (default: https://github.com/Tytosoft/Pakt/releases/latest/download); PAKT_FEED_URL is then
# <GITHUB_RELEASE_URL>/update.json if not set.
# Pre-releases (e.g. 1.0.0-rc.1) go into the channel "preview", everything else into "stable" (docs/releases.md).
# Result in release/<version>/: pakt-<version>-<architecture>.tar (amd64, arm64), *.cdx.json (SBOM of the crates
# and per architecture of the image), trivy.txt, update.json (update feed), pakt-deploy-<version>.zip, SHA256SUMS, *.sig and cosign.pub.
# For verification by the recipient see docs/security.md. The signing key is in .local/cosign.key; protected with
# COSIGN_PASSWORD (recommended). The agent is signed by tools/agent-sign.sh as well.
# For tests with a registry without HTTPS: --insecure, --registry-internal (name in the Docker network) and --network.
. "$(dirname "$0")/lib.sh"
quick=0 feed="" registry="" registry_internal="" network="bridge" insecure=0 platforms="linux/amd64,linux/arm64"
while [ $# -gt 0 ]; do
    case "$1" in
        --quick) quick=1 ;;
        --feed) feed="${2:?}"; shift ;;
        --registry) registry="${2:?}"; shift ;;
        --registry-internal) registry_internal="${2:?}"; shift ;;
        --network) network="${2:?}"; shift ;;
        --insecure) insecure=1 ;;
        --platforms) platforms="${2:?}"; shift ;;
        *) fail "Unknown option $1" ;;
    esac
    shift
done

version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1 | tr -d '\r')"
[ -n "$version" ] || fail "No version found in Cargo.toml."
out="$ROOT/release/$version"
dout="$DROOT/release/$version"
mkdir -p "$out"
# Tool images are pinned by digest (tag kept for readability): they see the release files before they are
# signed. To update: docker buildx imagetools inspect <image>:<tag> --format '{{.Manifest.Digest}}'
PYTHON_IMAGE="docker.io/library/python:3.13-alpine@sha256:b47659d21a60135f52f162f9a9234784dcef99bdbaf6cd57c8486bfd0eddb29d"
COSIGN_IMAGE="gcr.io/projectsigstore/cosign:v2.4.1@sha256:b03690aa52bfe94054187142fba24dc54137650682810633901767d8a3e15b31"
# cosign runs in the image as its own user and on Linux could not open .local/cosign.key (readable only by you);
# hence with your own ID.
COSIGN_AS=(--user "$(id -u):$(id -g)" -e HOME=/tmp)
TRIVY_IMAGE="docker.io/aquasec/trivy:0.76.2@sha256:8f6bb947dbc528902e11f2f5be52f7b519f6a39d5d148f41166f2040499768fb"

step() { echo; echo "== $*"; }
# What the containers write to release/ and .local/ belongs to the user again in the end (also on abort).
trap 'give_back "$PYTHON_IMAGE" "release/$version" "release/.scan-$version" "release/.trivy-$version" .local/cosign.key .local/cosign.pub' EXIT

step "Tools (cargo-deny, cargo-cyclonedx)"
"$ENGINE" build -q -t pakt-audit -f "$DROOT/tools/Dockerfile.audit" "$DROOT/tools" >/dev/null \
    || fail "Image for the check could not be built."

step "Dependencies: vulnerabilities, licences, provenance"
"$ENGINE" run --rm -v "$DROOT:/src" -v pakt-cargo:/usr/local/cargo/registry -v pakt-advisory:/usr/local/cargo/advisory-dbs \
    pakt-audit cargo deny --locked check 2>&1 | tee "$out/cargo-deny.txt" \
    || fail "cargo-deny reports problems (see $out/cargo-deny.txt). No release."

step "Bill of materials of the crates (CycloneDX)"
"$ENGINE" run --rm -v "$DROOT:/src" -v pakt-cargo:/usr/local/cargo/registry pakt-audit \
    sh -c "cargo cyclonedx --format json --spec-version 1.5 --override-filename sbom >/dev/null && for c in model server ui; do mv crates/\$c/sbom.json /src/release/$version/\$c.cdx.json; done" \
    || fail "SBOM could not be generated."

if [ $quick = 1 ]; then
    echo
    echo "Done (quick): $out"
    exit 0
fi

# Building for several architectures and the common image list come from Docker Buildx.
[ "$ENGINE" = docker ] || fail "Release images need Docker (with Podman only --quick). The release workflow on GitHub builds them."

step "Sign agent"
bash "$ROOT/tools/agent-sign.sh" || fail "Agent could not be signed."

step "Build images for production ($platforms)"
archs=()
for platform in ${platforms//,/ }; do
    case "$platform" in
        linux/amd64|linux/arm64) archs+=("${platform#linux/}") ;;
        *) fail "Platform $platform is not supported (linux/amd64, linux/arm64)." ;;
    esac
done
[ ${#archs[@]} -gt 0 ] || fail "No platform given."
# The runtime image runs commands of the target architecture while building (apt-get). For a foreign architecture
# Docker must be able to emulate it; otherwise the build aborts with "exec format error".
for arch in "${archs[@]}"; do
    "$ENGINE" run --rm --platform "linux/$arch" debian:trixie-slim true >/dev/null 2>&1 \
        || fail "Docker cannot run linux/$arch. Set up emulation once: docker run --privileged --rm tonistiigi/binfmt --install $arch (docs/releases.md)"
done
for arch in "${archs[@]}"; do
    # Without provenance from buildx (that comes with cosign): otherwise there would be a second entry "unknown" per architecture in the image.
    "$ENGINE" buildx build --platform "linux/$arch" --provenance=false --load -t "pakt:$version-$arch" -f "$DROOT/deploy/Dockerfile" "$DROOT" \
        || fail "Image for $arch could not be built."
    "$ENGINE" buildx build --platform "linux/$arch" --provenance=false --load -t "pakt-backup:$version-$arch" -f "$DROOT/tools/Dockerfile.backup" "$DROOT/tools" \
        || fail "Image for the backup ($arch) could not be built."
    # The name per architecture contains only that one; without --platform it also works with the classic image store.
    # Additionally as pakt:<version> and pakt-backup:<version>, as deploy/compose.yaml expects after "docker load"
    # (offline without a registry, deploy/update.sh file ...). Without the backup image compose does not start.
    "$ENGINE" tag "pakt:$version-$arch" "pakt:$version"
    "$ENGINE" tag "pakt-backup:$version-$arch" "pakt-backup:$version"
    "$ENGINE" save -o "$dout/pakt-$version-$arch.tar" "pakt:$version-$arch" "pakt:$version" "pakt-backup:$version" \
        || fail "Image for $arch could not be saved as a file."
    "$ENGINE" rmi "pakt:$version" "pakt-backup:$version" >/dev/null
done

# Space is tight on the CI runner: the build cache (Rust) is no longer needed after building.
if [ -n "${CI:-}" ]; then
    "$ENGINE" builder prune -af >/dev/null 2>&1 || true
    df -h / | tail -n 1
fi

step "Scan images for known vulnerabilities (Trivy) and bill of materials per architecture"
: > "$out/trivy.txt"
# Trivy reads exactly one image from an archive; the archive for the operator contains two (service and
# backup). Hence one scan archive per image, which disappears again afterwards.
# Trivy never sees the release directory: it reads the scan copies read-only and writes the SBOM into a
# separate directory; the SBOM is copied into the release afterwards (and signed with the rest).
scan="$ROOT/release/.scan-$version"
tout="$ROOT/release/.trivy-$version"
rm -rf "$scan" "$tout"
mkdir -p "$scan" "$tout"
dscan="$(docker_path "$scan")"
dtout="$(docker_path "$tout")"
for arch in "${archs[@]}"; do
    "$ENGINE" save -o "$scan/pakt.tar" "pakt:$version-$arch" || fail "Image for $arch could not be saved for Trivy."
    "$ENGINE" save -o "$scan/pakt-backup.tar" "pakt-backup:$version-$arch" || fail "Backup image for $arch could not be saved for Trivy."
    "$ENGINE" run --rm -v "$dscan:/s:ro" -v "$dtout:/o" -v pakt-trivy:/root/.cache "$TRIVY_IMAGE" image --quiet \
        --input "/s/pakt.tar" --format cyclonedx --output "/o/image-$arch.cdx.json" \
        || { rm -rf "$scan" "$tout"; fail "Trivy: bill of materials for $arch could not be generated."; }
    cp "$tout/image-$arch.cdx.json" "$out/image-$arch.cdx.json" || fail "Bill of materials for $arch could not be copied."
    for image in pakt pakt-backup; do
        echo "== $image ($arch)" >> "$out/trivy.txt"
        "$ENGINE" run --rm -v "$dscan:/s:ro" -v pakt-trivy:/root/.cache "$TRIVY_IMAGE" image --quiet \
            --input "/s/$image.tar" --severity HIGH,CRITICAL --ignore-unfixed --exit-code 1 >> "$out/trivy.txt" 2>&1 \
            || {
                rm -rf "$scan" "$tout"; cat "$out/trivy.txt"
                # With Trivy exit 1 also means "could not check" (e.g. database not loadable, disk full).
                if grep -q "FATAL" "$out/trivy.txt"; then fail "Trivy could not scan $image for $arch (see message above)."; fi
                fail "Trivy finds fixable vulnerabilities (HIGH/CRITICAL) in $image for $arch, see $out/trivy.txt. Update the base image and rebuild."
            }
    done
done
rm -rf "$scan" "$tout"
cat "$out/trivy.txt"

step "Update feed and package for the server"
feed_args=()
if [ -n "$feed" ]; then
    [ -f "$feed" ] || fail "Feed $feed not found."
    feed_args=(-v "$(docker_path "$(dirname "$feed")"):/feed:ro")
fi
python_feed=(--feed "/feed/$(basename "${feed:-x}")")
[ -n "$feed" ] || python_feed=()
[ -n "$registry" ] && python_feed+=(--registry "$registry")
read -r channel top_version < <("$ENGINE" run --rm -v "$DROOT:/src:ro" -v "$dout:/out" "${feed_args[@]}" "$PYTHON_IMAGE" \
    python -I /src/tools/release.py feed /src/CHANGELOG.md "$version" /out/update.json "${python_feed[@]}" | tr -d '\r') \
    || true
[ -n "${top_version:-}" ] || fail "Update feed could not be generated (see message above)."
release_url="${GITHUB_RELEASE_URL:-https://github.com/Tytosoft/Pakt/releases/latest/download}"
PAKT_FEED_URL="${PAKT_FEED_URL:-${release_url%/}/update.json}"
"$ENGINE" run --rm -v "$DROOT:/src:ro" -v "$dout:/out" "$PYTHON_IMAGE" \
    python -I /src/tools/release.py bundle /src "/out/pakt-deploy-$version.zip" --feed-url "${PAKT_FEED_URL:-}" || fail "Package for the server could not be generated."
"$ENGINE" run --rm -v "$DROOT:/src:ro" -v "$dout:/out" "$PYTHON_IMAGE" \
    python -I /src/tools/release.py installer /src /out/pakt-installer.sh --base-url "${release_url%/}" \
    --feed-path /update.json --dl-path / || fail "Loader could not be generated."

step "Checksums and signature (cosign)"
files=()
for path in "$out"/*; do
    name="$(basename "$path")"
    [ -f "$path" ] || continue
    case "$name" in *.sig|*.txt|SHA256SUMS|cosign.pub) continue ;; esac
    files+=("$name")
done
(cd "$out" && sha256sum "${files[@]}" > SHA256SUMS)
if [ -z "${COSIGN_PASSWORD:-}" ]; then
    warn "COSIGN_PASSWORD is not set: the signing key is then not protected by a password."
fi
pw="COSIGN_PASSWORD=${COSIGN_PASSWORD:-}"
mkdir -p "$LOCAL"
if [ ! -f "$LOCAL/cosign.key" ]; then
    "$ENGINE" run --rm "${COSIGN_AS[@]}" -e "$pw" -v "$DLOCAL:/k" -w /k "$COSIGN_IMAGE" generate-key-pair >/dev/null \
        || fail "cosign: key pair could not be generated."
    echo "New key pair: .local/cosign.key (secret) and .local/cosign.pub (publish)."
fi
cp "$LOCAL/cosign.pub" "$out/cosign.pub"
for name in SHA256SUMS "${files[@]}"; do
    "$ENGINE" run --rm "${COSIGN_AS[@]}" -e "$pw" -v "$DLOCAL:/k:ro" -v "$dout:/r" "$COSIGN_IMAGE" sign-blob --yes --tlog-upload=false \
        --key /k/cosign.key --output-signature "/r/$name.sig" "/r/$name" >/dev/null 2>&1 \
        || fail "cosign: $name could not be signed."
done

if [ -n "$registry" ]; then
    step "Push images to the registry and sign them"
    internal="${registry_internal:-$registry}"
    flags=(--yes --tlog-upload=false --key /k/cosign.key)
    [ $insecure = 1 ] && flags+=(--allow-insecure-registry --allow-http-registry)
    [ -n "${REGISTRY_USER:-}" ] && flags+=(--registry-username "$REGISTRY_USER" --registry-password "${REGISTRY_PASSWORD:-}")
    # Moving names: preview for pre-releases; stable and latest only for the newest stable version.
    if [ "$channel" = "preview" ]; then moving=(preview)
    elif [ "$top_version" = "$version" ]; then moving=(stable latest)
    else moving=(); fi
    for pair in "pakt $registry" "pakt-backup $registry-backup"; do
        read -r name target <<< "$pair"
        # One name per architecture, from them a common list: docker pull then picks the matching
        # architecture by itself, on x86_64 as on ARM.
        sources=()
        for arch in "${archs[@]}"; do
            "$ENGINE" tag "$name:$version-$arch" "$target:$version-$arch"
            "$ENGINE" push "$target:$version-$arch" >/dev/null || fail "Push of $target:$version-$arch failed (docker login?)."
            sources+=("$target:$version-$arch")
        done
        tags=(-t "$target:$version")
        for tag in "${moving[@]}"; do tags+=(-t "$target:$tag"); done
        "$ENGINE" buildx imagetools create "${tags[@]}" "${sources[@]}" >/dev/null \
            || fail "Common list for $target:$version could not be created."
        digest="$("$ENGINE" buildx imagetools inspect "$target:$version" --format '{{.Manifest.Digest}}' | tr -d '\r')"
        [ -n "$digest" ] || fail "Digest of $target:$version not readable."
        ref="${target/#"$registry"/$internal}@$digest"
        # --recursive: the list and every image in it, so that a directly pulled arm64 image can be verified too.
        "$ENGINE" run --rm --network "$network" "${COSIGN_AS[@]}" -e "$pw" -v "$DLOCAL:/k:ro" "$COSIGN_IMAGE" sign --recursive "${flags[@]}" "$ref" >/dev/null 2>&1 \
            || fail "cosign: $ref could not be signed."
        echo "Signed: $target:$version for ${archs[*]} ($digest)"
    done
fi

echo
echo "Release $version done: $out"
echo "Verify: cosign verify-blob --key cosign.pub --signature pakt-$version-${archs[0]}.tar.sig --insecure-ignore-tlog=true pakt-$version-${archs[0]}.tar"
