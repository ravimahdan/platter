# Contributing

Thank you for helping. Reports of what went wrong are as welcome as code.

Platter is under the GNU General Public License, version 3 or later ([LICENSE](LICENSE)). What you contribute comes under the same licence, and stays yours.

## Report a problem

Use the form for bug reports. Before that, please look whether [docs/KNOWN_ISSUES.md](docs/KNOWN_ISSUES.md) or an open report has it already.

**If files were lost or damaged, say so in the title.** Those come first.

Anything that could be used to harm others belongs into a private report, see [SECURITY.md](SECURITY.md).

## Suggest something

[ROADMAP.md](ROADMAP.md) lists what is planned and what was decided against, with the reasons. Describe what you want to get done, not only the button.

## Change the code

1. For anything larger than a small fix, open an issue first, so that no work is wasted.
2. [docs/DEVELOPING.md](docs/DEVELOPING.md) shows how to build, test and add a feature, and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) where things are.
3. Fix a bug together with a test that fails without the fix.
4. Run `make check`. It has to pass without warnings.
5. Add a line to [CHANGELOG.md](CHANGELOG.md) under "Unreleased", if users will notice the change.
6. Open a pull request. One topic each is easier to read.

### What every change has to keep

* Nothing the user has is overwritten or lost, also when something fails halfway.
* The window never waits for a drive or for another program.
* What fails is said in plain words.
* No network, except through the desktop (GVfs) when somebody asks for it; no collecting of data.
* Tests never touch real files.

## Translations

They are not possible yet. [docs/TRANSLATING.md](docs/TRANSLATING.md) says what is missing.

## Behaviour

Please read the [code of conduct](CODE_OF_CONDUCT.md).
