# ortograf

Restores the standard spelling of French typed fast, without accents and with
simplified words:

```console
$ echo "il va a la biblioteqe avec deus filosofes" | ortograf correct
il va à la bibliothèque avec deux philosophes
```

The correction runs on the computer, without a network connection. It only
chooses between the words that share a simplified spelling, so it can choose the
wrong word, but it does not rephrase a text.

## Simplified spelling

Each rule removes or replaces letters that a dictionary can restore. No rule is
mandatory, so a text can mix the simplified and the standard spelling.

| Rule                                                     | Standard                  | Simplified            |
| -------------------------------------------------------- | ------------------------- | --------------------- |
| No diacritics                                            | été, ça, cœur             | ete, ca, coeur        |
| Single consonants, except the double s                   | appartement               | apartement            |
| `f`, `t` and `r` for `ph`, `th` and `rh`                 | philosophie, bibliothèque | filosofie, biblioteqe |
| No silent h                                              | homme                     | ome                   |
| `i` for a `y` between consonants or at the end of a word | système, papy             | sisteme, papi         |
| `q` for `qu` before a vowel                              | quelque                   | qelqe                 |
| `s` for a final `x`                                      | deux                      | deus                  |

Words of one or two letters only lose their diacritics.

## Usage

Install the tools of `mise.toml` with `mise install`. Then `mise run install`
compiles the `ortograf` command, and installs it with cargo.

- `ortograf build` downloads the public data and builds the model. The other
  commands need it
- `ortograf correct [FILE]` corrects a file, or the standard input, and writes
  the result to the standard output. `--changes` also lists the changed words on
  the standard error
- `ortograf evaluate FILE...` measures the correction on correct texts: it
  simplifies their words, corrects them, and lists the words that differ from
  the original

The model is `ortograf/model.sqlite` in the data directory of the user,
`~/.local/share` by default on Linux.

## Settings

`ortograf/config.toml`, in the configuration directory of the user, `~/.config`
by default on Linux, holds the words and the abbreviations of the user. This
file is optional, and `config.example.toml` is an example of it.

## Correction

1. The text is split into words. Code between backquotes, addresses, paths,
   identifiers and acronyms stay as they are
2. An abbreviation of the settings is replaced by its full text, and a word of
   the settings gets the spelling that it has there
3. A known word typed with letters that its simplified spelling lacks, such as
   "où" or "salle", stays as it is. So does a known word with a capital inside a
   sentence, which can be a name
4. For each other word, the model lists the words with the same simplified
   spelling. The correction then keeps the most probable sequence of words in
   each sentence. The probability of a word depends on the two words before it

## Limits

- Typing errors are not corrected
- A missing apostrophe is not restored: "qelle" gives "quelle", never "qu'elle"
- A correct word can be replaced when it is also the simplified spelling of
  another one, such as "passe" and "passé". "ou" at the start of a sentence
  often becomes "où", because the sentences of Tatoeba hold many questions
- An English or technical word can be replaced by a French one, such as "path"
  by "pat". To prevent this, add the word to the settings

## Development

`mise run test` runs the tests. `mise run lint` runs clippy on the code, and
checks the format of the files. `mise run fmt` formats the files.

## Data

The model is built from two public sources, each under its own license:

- [Lexique](http://www.lexique.org), a lexicon of French, under CC BY-SA 4.0
- The French sentences of [Tatoeba](https://tatoeba.org), under the licenses
  that its [downloads page](https://tatoeba.org/downloads) describes

## License

MIT, as `LICENSE` states.
