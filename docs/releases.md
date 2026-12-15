# Versions and support

[Deutsche Version](de/releases.md)

## Channels

| Channel | For | Versions |
|---|---|---|
| **stable** (`stable`) | production, default | `1.0.0`, `1.0.1`, `1.1.0` … |
| **preview** (`preview`) | test instances, trying things early | `1.1.0-rc.1`, `1.1.0-rc.2` … |

Administrators choose the channel under **Administration → Operations → Version and updates**. The choice only controls
the notices (bottom left in the navigation and under Administration → Operations); updates are installed with
`deploy/update.sh` (from the download: `deploy/update.sh file <archive>`), security updates automatically by cron if you
wish ([operations.md](operations.md#updating)). Preview versions never appear in the stable channel.

## What support covers

Pakt is free and open source (AGPL-3.0). Maintenance works like this:

| | Scope |
|---|---|
| **Feature updates** | only in a new series (x.y) |
| **Security updates** | for every series, **5 years** from the series' release |
| **Bug fixes** | 12 months from the series' release |

New features only come in a new series (`1.1.0`, `1.2.0`); within a series (`1.0.1`, `1.0.2`) there are only fixes.
Whoever stays on a series receives its security updates until the end of the period. Pakt shows this under
**Administration → Operations → Version and updates**.

To keep the effort small: **few series** (aim: one a year, at most two). At most five series are then maintained in
parallel, and only those actually in use. Most security updates concern dependencies (crates, base image) and are a
rebuild per series with `tools/supply-chain.sh`. Operators update PostgreSQL and Caddy independently with
`deploy/update.sh base`.

The 5-year period follows the EU Cyber Resilience Act (support period generally at least five years, security updates
free of charge; obligations apply from December 2027, reporting of exploited vulnerabilities since September 2026).

The date is stated per version in [CHANGELOG.md](../CHANGELOG.md) ("supported until YYYY-MM-DD" = end of security
updates), in the update feed and under **Administration → Operations**. Pakt points it out 60 days before the end
(health check "Support"), and the self-check reports an expired version as an error. After the end Pakt keeps running
but receives no more security updates.

## Updating

```sh
deploy/update.sh stable       # latest stable version
deploy/update.sh security   # only the security update of your own series, e.g. 1.0.0 → 1.0.1
deploy/update.sh preview      # latest preview
deploy/update.sh 1.0.1        # exactly this version
deploy/update.sh file pakt-1.0.1-amd64.tar   # from the GitHub release, without a registry
```

`stable`, `preview` and `security` ask the update feed (`PAKT_UPDATE_FEED`). Without a registry (`PAKT_IMAGE` empty)
they only name the files of the GitHub release and exit with code 3; install with `file`. In every case the script
checks the image signature, makes a fresh backup, tests the migrations on a copy and switches back on failure (see
[operations.md](operations.md#updating)).

## Changelog

[CHANGELOG.md](../CHANGELOG.md) is written in English. It is the source for the version history shown in Pakt and for
the update feed (`update.json`). [CHANGELOG.de.md](../CHANGELOG.de.md) is the German translation and has the same
sections. Each version starts with a heading in this format:

- `## 1.0.0 – 2026-12-15 (supported until 2031-12-15)` – a new series
- `## 1.1.0 – 2027-02-01 (supported until 2032-02-01)` – the next series
- `## 1.0.1 – 2027-02-10 (security update, supported until 2031-12-15)` – security update; keep the date of the series
- `## 1.1.0-rc.1 – 2027-01-15 (preview)` – preview version

The marker "security update" highlights the version in the update feed, under Administration → Operations and in the
health check; "preview" puts it into the preview channel only.

## Publishing a release

1. Set the version in `Cargo.toml`, add a section to `CHANGELOG.md` (English, headings as above) and the translated
   section to `CHANGELOG.de.md`.
2. Sign and check the agent, run `tools/third-party-licenses.py` (licences of third-party components) and run all tests
   ([development.md](development.md#tests)).
3. **Downloads only via GitHub.** The release contains the loader `pakt-installer.sh` (with the signing key) and
   `update.json`. Both point to `https://github.com/Tytosoft/Pakt/releases/latest/download`; `PAKT_FEED_URL` becomes
   `<that address>/update.json`. Set `GITHUB_RELEASE_URL` to override it (e.g. for a fork).
4. `PAKT_FEED_URL=https://…/update.json tools/supply-chain.sh --registry …` builds, scans, signs and writes
   `update.json` with channels. Images are built for **x86_64 and ARM** (`linux/amd64`, `linux/arm64`): one name per
   architecture (`:<version>-amd64`, `:<version>-arm64`) and above them a shared list under `:<version>`, `:stable` and
   so on; `docker pull` picks the right architecture on every server by itself. The list and both images are signed
   (cosign `--recursive`). As files, `pakt-<version>-amd64.tar` and `pakt-<version>-arm64.tar` are part of the release;
   Trivy checks both.
   Moving tags in the registry: `:preview` for previews, `:stable` and `:latest` only for the latest stable version.
   On GitHub the workflow `release.yml` does this when a tag `v<version>` is pushed
   (`git tag v1.0.1 && git push origin v1.0.1`): images to `ghcr.io/<owner>/pakt` and `…/pakt-backup`, files as a
   GitHub release. It needs the secrets `COSIGN_KEY`, `COSIGN_PUB`, `COSIGN_PASSWORD` and `AGENT_SIGNING_KEY` (header
   of `release.yml`) and never creates keys itself.
5. **Building for the other architecture.** The build compiles the service natively for the target architecture
   (cross-compilation); only the short `apt-get` steps of the runtime images run in the foreign architecture. For that
   the building machine needs QEMU emulation once:

   ```sh
   docker run --privileged --rm tonistiigi/binfmt --install arm64   # until the next reboot
   # permanently on Arch/CachyOS: pacman -S qemu-user-static qemu-user-static-binfmt
   # Debian/Ubuntu: apt install qemu-user-static binfmt-support
   ```

   On an ARM machine use `--install amd64` accordingly. Without emulation `tools/supply-chain.sh` stops with this hint;
   `--platforms linux/amd64` then builds only one architecture. On GitHub the workflow sets up the emulation itself.
6. **Check the release.** The workflow uploads every file from `release/<version>/` to the GitHub release: both archives
   `pakt-<version>-amd64.tar` and `pakt-<version>-arm64.tar`, `pakt-deploy-<version>.zip`, each with its `.sig`,
   `pakt-installer.sh` with its `.sig`, `SHA256SUMS` with its `.sig`, `cosign.pub` and `update.json`. The loader fetches
   the zip, the archive and their `.sig` from there; if a file is missing, the installation fails. Check that the
   release is complete before publishing it.
7. **Security update for the previous series**: branch off from that series, take over only the fix, increase the patch
   number and pass `--feed <current update.json>` so that newer versions stay in the feed. Migrations must not use a
   number that already exists in the newer series.

Promising a period means keeping it: whoever publishes a release plans the security updates of the previous series
along with it.
