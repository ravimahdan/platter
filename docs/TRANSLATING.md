# Translating Platter

**There is no translation yet, and no way to load one.** The texts are in the code, in English. This page says what is prepared, what is missing, and how a translation should be added, so that the first person who wants to do it does not have to start from nothing.

## What follows your language already

* **Dates and times.** `core/dates.rs` asks the C library whether the language counts hours to 12 and names the month first. Settings → Dates overrules it.
* **Names of the usual folders** such as `Bilder` or `Téléchargements`, from `user-dirs.dirs`.
* **Names of apps** in "Open with", from the `Name[de]` lines of their `.desktop` files.
* **Any script in file names.** The fonts of the system are used for what the built-in one does not have.
* **One and many.** `core::fmt::plural` is the only place that decides between "1 item" and "2 items".

## What is missing

1. **A function that looks up a text.** Every text for users would go through it: `t("Move to Trash")`.
2. **More than two forms for numbers.** Polish or Arabic have more. `plural` has the number, so only this one function changes.
3. **Whole sentences.** A few are put together from parts, mostly in `core/ops/mod.rs` (`why`, `explain`) and `ui/dialogs.rs`. Other languages order words differently, so they need places to fill in: `t("{name} cannot be moved: {reason}")`.
4. **From right to left.** egui does not lay out Arabic or Hebrew correctly today. These languages have to wait for it.
5. **Names of months and weekdays** in `core/dates.rs`.

## The way to do it

[Fluent](https://projectfluent.org) (crate `fluent-bundle`) fits best: it knows plural forms, and its files can be read by people who do not program. `gettext` works too, but needs a C library or a second tool.

1. Add `core/words.rs` with `t`, which reads `LC_ALL`, `LC_MESSAGES` and `LANG`, and falls back to English for every single text that is missing.
2. Put the English texts into `assets/words/en.ftl`, one view at a time. Start with `ui/menus.rs`: its texts are short and stand alone.
3. Build the files into the program with `include_str!`, so that every package has them.
4. Add a test that every text named in the code is in `en.ftl`, and that every translation fills in the same places.
5. The tests of the window look for controls by their English names. They must set `LC_ALL=C`.

Then a translation is one new file, such as `assets/words/de.ftl`. Also translate `Name`, `GenericName` and `Comment` in `packaging/linux/platter.desktop.in`, and the summary in `platter.metainfo.xml.in`.

## Rules for translators

* Say it the way other programs in your language do: "Papierkorb", not a new word.
* Keep the tone: plain, short, no jargon. Say what happens to the files.
* German and Finnish words are long. Look at the window at its smallest size, 480 pixels wide.
* A language counts as supported only after somebody who speaks it has used the whole app in it.
