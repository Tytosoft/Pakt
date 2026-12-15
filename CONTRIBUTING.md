# Contributing to Pakt

Thanks for taking a look. Bug reports, ideas and pull requests are all welcome. Pakt is maintained by one person,
so a short, focused change gets reviewed much faster than a large one.

## Before you start

- **Bugs:** open an [issue](https://github.com/Tytosoft/Pakt/issues/new/choose) with the version (bottom of the
  navigation in Pakt), what you did and what happened instead.
- **Larger changes or new features:** please open an issue first and describe what you have in mind. That way we can
  agree on the approach before you spend an evening on it.
- **Security problems:** please do not open a public issue. Report them privately as described in
  [SECURITY.md](SECURITY.md).

## Building and testing

You only need Docker and bash; everything else runs in containers. On Windows, use Git Bash or WSL.

```sh
./build.sh --serve --detach     # build and start with sample data at http://127.0.0.1:8090
tools/check.sh unit             # unit tests
tools/check.sh all              # unit, API, browser, accessibility and translation checks (about 35 minutes)
```

The layout of the repository and all test commands are described in [docs/development.md](docs/development.md).

## Pull requests

- One topic per pull request. Keep unrelated formatting or refactoring out of it.
- Run `cargo fmt --all` and make sure `tools/check.sh all` passes. The CI runs the same checks.
- New behaviour needs a test: an API check in `tools/api-test.py` or a step in `tools/ui-test.mjs`.
- Add a line to the "Unreleased" section in `CHANGELOG.md` (and `CHANGELOG.de.md` if you can).
- Database changes go into a new migration in `crates/server/migrations/`. Existing migrations are never edited,
  because installed databases check their checksums.

## Texts and translations

The interface is bilingual. Texts in the Rust source are written in German and act as keys;
`crates/ui/i18n/en.tsv` holds the English translation for each of them. If you add or change a text, add or update
its line in `en.tsv`. `tools/check.sh i18n` lists texts without a translation. You don't need to speak German: write
the English line and mention it in the pull request, and the German key will be sorted out during review.

## Licence

Pakt is licensed under the [GNU Affero General Public License 3.0](LICENSE). By submitting a pull request you agree
that your contribution is published under the same licence.
