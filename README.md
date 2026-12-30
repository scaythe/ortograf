# ortograf

Restores the standard spelling of French typed without accents, apostrophes,
hyphens or capitals, and with simplified words:

```console
$ echo "aujourdhui il va a la biblioteqe avec deus filosofes" | ortograf correct
Aujourd'hui il va à la bibliothèque avec deux philosophes
```

The correction runs on the computer, without a network connection. It can choose
the wrong word, but it does not rephrase a text.

## Simplified spelling

Each rule removes or replaces letters that a dictionary can restore. No rule is
mandatory, so a text can mix the simplified and the standard spelling.

| Rule                                                     | Standard                  | Simplified            |
| -------------------------------------------------------- | ------------------------- | --------------------- |
| No diacritics                                            | été, ça, cœur             | ete, ca, coeur        |
| Single consonants, except `ss`, and `ll` after an `i`    | appartement               | apartement            |
| `f`, `t` and `r` for `ph`, `th` and `rh`                 | philosophie, bibliothèque | filosofie, biblioteqe |
| No silent h                                              | homme                     | ome                   |
| `i` for a `y` between consonants or at the end of a word | système, papy             | sisteme, papi         |
| `q` for `qu` before a vowel                              | quelque                   | qelqe                 |
| `s` for a final `x`                                      | deux                      | deus                  |

Words of one or two letters only lose their diacritics.

Apostrophes, hyphens and capitals can be left out too: "lhomme" for "l'homme",
"estce" or "est ce" for "est-ce", "paris" for "Paris".

Sometimes, the simplified spelling of a word is another word: "dis" for "dix",
"sale" for "salle". The correction then keeps the typed word, unless the other
one is much more probable in the sentence: "il a dis ans" gives "il a dix ans",
but "une assiette sale" stays.

A word can also be typed as it sounds: "orkestre" for "orchestre", "bato" for
"bateau", "sience" for "science". This only works when what is typed is not a
word. When it is the simplified spelling of a word, the correction prefers that
word, unless one that sounds like the typed one is much more probable in the
sentence: "le meson" gives "le méson", but "à la meson" gives "à la maison".

Several proposals to reform French spelling have rules like these, for example
the Beslais report of 1965 and the
[dictionary of the EROFA association](https://www.lambert-lucas.com/wp-content/uploads/2022/11/OA-dictionnaire-EROFA.pdf).
EROFA keeps the accents and the `qu`.

## Marked words

`_` or a backquote before a word prevents its correction. The program adds the
closing mark when it is missing:

| Typed                      | Markdown result            |
| -------------------------- | -------------------------- |
| `un _commit`               | `Un _commit_`              |
| ``lance `make``            | `` Lance `make` ``         |
| `une _pull request_`       | `Une _pull request_`       |
| `` lance `make install` `` | `` Lance `make install` `` |

Without a closing mark, the opening one only covers the next word. A word marked
by a single `_` also stays as it is in the rest of the text, where it does not
need the mark.

## Quotes

Text between two `"` stays as it is, even across several paragraphs. Use this to
protect pasted text. A `"` that is never closed protects nothing. Text between
`«` and `»` is corrected.

If the quoted text itself contains a `"`, the protection ends at the first `"`
that can close the quote, and the rest of the quoted text may be corrected.

## Usage

On Linux x86-64, run `mise use --global github:scaythe/ortograf` to install the
latest release with [mise](https://mise.jdx.dev).

To compile the `ortograf` command instead, install the tools of `mise.toml` with
`mise install`. Then `mise run install` compiles it and installs it with cargo.

- `ortograf build` downloads the public data, partly with Git, and builds the
  model. The other commands need this model
- `ortograf correct [FILE]` corrects a file, or the standard input, and writes
  the result to the standard output
  - `--format` chooses the format of the result: `markdown`, the default,
    `html`, or `text`, which removes the marks of the marked words and leaves
    any other Markdown as it is
  - `--changes` also lists the changed words on the standard error, then the
    doubtful ones. When a word is changed because of the way it was typed, the
    name of the matching `[typing]` option follows it, such as
    `missing_accents`. No option name is shown for a new capital or for the text
    of an abbreviation. Each doubtful word is shown after a `?`, between
    brackets in the text around it. The possible words follow, the most probable
    first, and the result uses the first one. The percentage of a word is its
    probability among all the possible ones, and `(typed)` marks the typed word
- `ortograf readings [FILE]` lists the possible readings of each part of a text,
  without choosing between them. The output has one JSON object per line, for
  use by other programs
- `ortograf evaluate [FILE...]` measures how well the correction restores the
  spelling of the files, or of the standard input. It corrects them once with
  simplified words and once as they are, then corrects each distinct word on its
  own. For each of these three corrections, it lists the words that differ from
  the original. The lists also include the errors of the original that the
  correction fixes

The model is `ortograf/model.sqlite` in the data directory of the user,
`~/.local/share` by default on Linux.

## Window

The `ortograf-gui-gnome` program opens a window that shows the correction of a
text while it is typed. It needs GNOME. If the model is missing, or comes from
an incompatible version of ortograf, the program first builds one, as `ortograf
build` does. The releases only contain the `ortograf` command. To compile the
window, run `mise run build-gui-gnome`, which needs podman and writes the
program `target/gui-gnome/release/ortograf-gui-gnome`. To open the window from
any application, add a custom shortcut for this program in the settings of
GNOME.

- The `Insert` button, or Ctrl+Enter, closes the window and pastes the corrected
  text in the application used before. The first time, GNOME asks for the
  permission to control the keyboard. The program pastes with Shift+Insert, so
  this shortcut must paste the clipboard in that application
- The `Copy` button, or Ctrl+Shift+Enter, copies the corrected text and closes
  the window
- The list at the top left chooses the format of the result
- Ctrl+Q or Ctrl+W closes the window and drops the text

The two buttons replace the content of the clipboard.

## Input method

The input method corrects a text directly in the application where it is typed.
It suits a sentence better than a long text. It works with IBus, the input
method framework of GNOME.

To install it, run `ortograf input-method install`, which restarts IBus, then
add "ortograf" to the French input sources in the settings of GNOME. To use the
input method, select "ortograf" among the input sources.

To remove the input method, remove "ortograf" from the input sources, then
delete the files that the installation wrote:

- `ortograf/ibus/ortograf.xml`, in the data directory of the user, declares the
  input method to IBus
- `systemd/user/org.freedesktop.IBus.session.GNOME.service.d/ortograf.conf`, in
  the configuration directory of the user, makes IBus read the first file

The typed text is underlined until it is inserted, and its correction appears in
a bubble next to it. Meanwhile:

- Enter inserts the corrected text, without a line break
- Escape inserts the typed text as it is
- Left, Right, Home, End, Backspace and Delete edit the typed text. With Ctrl,
  Left, Right, Backspace and Delete work by word
- Tab changes the format of the corrected text: Markdown, HTML, then plain text
- Up, Down, Page Up and Page Down do nothing

When no text is underlined, all these keys go to the application. If you click
elsewhere in the text or focus another field, the underlined text moves there.
Nothing is corrected in a field that the application declares as a password or a
PIN.

You can also change the format from the input source menu of GNOME. The format
goes back to Markdown when IBus restarts.

## Settings

`ortograf/config.toml`, in the configuration directory of the user, `~/.config`
by default on Linux, holds the words and the abbreviations of the user, and a
description of how they type. This file is optional, and `config.example.toml`
is an example of it.

The `[typing]` section describes how you type, on purpose or by mistake. Each
option is `true` by default. Set it to `false` when you never type this way: the
correction then takes what you typed as intended.

- `missing_accents`: you leave out accents, as in "cote" for "côté". When it is
  `false`, the correction only adds the accents that leave no choice: "deja"
  gives "déjà", "debute" gives "débute", and "regles" stays as it is, because it
  can be "règles" or "réglés"
- `simplified_by_rules`: you use the rules of the
  [simplified spelling](#simplified-spelling), as in "pome" for "pomme". This
  option does not include the rule that removes the diacritics, which
  `missing_accents` covers
- `written_by_sound`: you write words as they sound, beyond these rules, as in
  "mezon" for "maison"
- `mixed_verb_endings`: you mix the endings of a verb that sound the same, as in
  "mangé" for "manger" or "prit" for "pris". When it is `false`, the correction
  keeps the typed ending. Whatever the value of this option, the correction does
  not fix agreement errors, so "mangé" never gives "mangée"

A correction that involves two of these ways of typing needs both options to be
`true`. For example, "manger" for "manjé" needs `written_by_sound` and
`mixed_verb_endings`. The words and the abbreviations of the settings do not
depend on these options.

An abbreviation can stand for several texts, such as the singular and the plural
of a word. The correction then uses the rest of the sentence to choose one.

## Correction

1. The text is split into words. Marked words, text between two `"`, addresses,
   paths, identifiers and acronyms stay as they are
2. An abbreviation of the settings is replaced by the text that it stands for,
   and a word of the settings gets the spelling that it has there. Both are also
   recognized after "l", "d" or "qu": with "API" in the settings, "lapi" gives
   "l'API"
3. An expression of the lexicon typed as separate words, such as "sine qua non",
   is corrected as a whole
4. A known word with a capital inside a sentence stays as it is, because it can
   be a name. A known word typed with diacritics keeps them, except in the
   ending of a verb, which step 7 can replace. The word can also get more
   diacritics, such as "désolé" for "désole"
5. For each other word, the model lists the readings with the same simplified
   spelling. A reading is a word, several words joined by a hyphen, or a word
   after an elided one such as "l'". For an unknown word, the model also guesses
   its most probable pronunciations in French, and lists the words that have one
   of them. A word that only sounds like the typed one has to be much more
   probable than the words with the same simplified spelling: "à la meson" gives
   "à la maison", but "le meson" gives "le méson". Among the words with the same
   sound, one that only adds silent letters to another is less probable when
   these letters were not typed. For "bato", "bateaux" is less probable than
   "bateau" because of its silent "x". When an unknown word is a French word
   typed without its diacritics, the correction does not leave it as it is, even
   if that French word is rare. An unknown word with a capital inside a sentence
   is an exception, because it can be a name. The correction either leaves it as
   it is, or only adds diacritics, apostrophes or hyphens.

   A typed diacritic counts too: "interessé" gives "intéressé", and "intéresse"
   only when it is much more probable.

   The correction then keeps the most probable sequence of words in each
   sentence. The probability of a word depends on the two words before it. When
   these two words rarely appear together in the sentences used to build the
   model, the probability depends more on the previous word alone, and on the
   grammatical category of the word itself. For example, an infinitive often
   follows "à", but almost never "a"
6. An unknown word that is common in English, such as "layer", can stay as it
   is. The more frequent it is in English, the more likely it is to stay. An
   English word that is also a French word without its diacritics, such as
   "immediate", only stays when it is much more frequent than the French word.
   "l", "d" and "qu" are separated from the English word after them:
   "lunderscore" gives "l'underscore"
7. A typed word that exists is replaced only by a word that is much more
   probable. The difference must be greater for a word with other letters, such
   as "salle" for "sale", than for a word with other accents, such as "passé"
   for "passe". It must also be greater when the typed word already has
   diacritics, as "désole" does

   A typed form of a verb can also be replaced by another one that sounds the
   same, if it is much more probable: "il va mangé" gives "il va manger"
8. The first word of each sentence and of each paragraph gets a capital. After a
   line that ends with a comma or a colon, such as the greeting of a letter, the
   first word stays as it is. So does the first word of a list item or of a
   title

## Limits

- Typing errors are not corrected
- When two words share a simplified spelling, such as "passe" and "passé", the
  correction can choose the wrong one
- A name that is also a common word, such as "Pierre", does not get its capital
- An English or technical word can be replaced by a French one that is spelled
  or sounds like it, such as "toml" by "ton", when the model has no better word
  for the sentence. To prevent this, mark the word or add it to the settings
- In the input method, versions of kitty before 0.51 always show the cursor at
  the end of the typed text
- In the input method, the characters typed with the Compose key or a dead key
  are missing from the typed text. For example, a dead circumflex then "e" gives
  "e"

## Development

The correction can also be used as a library, and `lib/src/lib.rs` lists its
steps. `mise run test` runs the tests. `mise run lint` runs clippy on the code
and arbitre on the workflows, and checks the format of the files. `mise run fmt`
formats the files. `mise run lint-gui-gnome` runs clippy on the code of the
window, in the container that `mise run build-gui-gnome` uses.

To publish a release, run the "Release" workflow from the Actions tab of GitHub,
and give it the version, such as `0.1.0`. It checks the code, compiles the
command, then creates the release and its tag. The sources do not hold the
version, so a command compiled without this workflow gives `development` as its
version.

## Data

The model is built from these public sources, each under its own license:

- [Lexique](http://www.lexique.org), a lexicon of French with the pronunciation
  of the words, under CC BY-SA 4.0
- [Lexique-Infra](http://www.lexique.org/databases/Lexique-Infra/), the words of
  Lexique split into groups of letters with their sounds, under CC BY-SA 4.0
- The French sentences of [Tatoeba](https://tatoeba.org), under the licenses
  that its [downloads page](https://tatoeba.org/downloads) describes
- The English words of
  [FrequencyWords](https://github.com/hermitdave/FrequencyWords), with their
  frequency in the subtitles of films, under CC BY-SA 4.0
- The French sentences of technical documentation:
  - [MDN Web Docs](https://github.com/mdn/translated-content), under CC BY-SA
    2.5
  - [Kubernetes](https://github.com/kubernetes/website), under CC BY 4.0
  - [Pro Git](https://github.com/progit/progit2-fr), under CC BY-NC-SA 3.0,
    which forbids commercial use

The model leaves out the sentences with a misspelled word, such as "déja" for
"déjà". A word counts as misspelled when a word of Lexique that only differs by
its diacritics is much more frequent. If both spellings are in Lexique, such as
"coté" and "côté", a word only counts as misspelled where the other spelling is
much more frequent both after the previous word and before the next one.

## License

MIT, as `LICENSE` states.
