# Keys

The keys of the [tree](index.md), each action with its default keys:

| Action | Keys | What it does |
| --- | --- | --- |
| `down` | `down`, `j` | move down |
| `up` | `up`, `k` | move up |
| `first` | `home`, `g` | first row |
| `last` | `end`, `shift-g` | last row |
| `page_up` | `pageup` | one page up |
| `page_down` | `pagedown` | one page down |
| `open` | `right`, `l` | open the row |
| `close` | `left`, `h` | close the row |
| `collapse_all` | `z` | collapse every row |
| `expand_all` | `shift-z` | expand every row |
| `check` | `space` | check or uncheck the row |
| `check_safe` | `a` | check every safe target |
| `check_all` | `shift-a` | check all but unconfirmed protected targets, asks first |
| `uncheck_all` | `u` | uncheck everything |
| `sort` | `s` | sort by size, by risk or by name |
| `reverse` | `shift-s` | reverse the order |
| `clean` | `enter`, `d` | review the checked items and clean them |
| `rescan` | `r` | scan again |
| `help` | `?` | show the keys |
| `quit` | `q`, `esc`, `ctrl-c` | quit |

`quit` also stops a running clean, once the item running now ends.

## Change them

Run `purga config` to print the built-in `config.yaml` for your installed version. It prints the defaults even if you have a settings file. Copy only the actions you want to change so the others pick up new defaults when you upgrade.

Write a `keys` section in `config.yaml` in the [config directory](../files.md):

```yaml
keys:
  down: [n, down]
  check_safe: [x]
  quit: [q, shift-q, ctrl-c]
```

- An action the section names gets exactly the keys listed.
- Every other action keeps its defaults, minus any key the file took.
- `r` reads the file again, so an edit counts without restarting. If the file can't be used then, the keys stay as they were, and the help key says why.

Some files aren't used: one with an unknown action or key, an empty list, one key for two actions, or an action left with no key. Then the header says so, and the help key shows why.

`purga` no longer reads `keys.yaml`. If you wrote one, move its lines under `keys:` in `config.yaml`.

??? note "How to write a key"

    A key is one character or a name: `space`, `enter`, `esc`, `tab`, `backspace`, `delete`, `insert`, `up`, `down`, `left`, `right`, `home`, `end`, `pageup`, `pagedown`. `f1` to `f24` name the function keys.

    - `alt-` in front of a key with a Latin name holds it with Alt, such as `alt-x` or `alt-up`.
    - `ctrl-` in front of a Latin letter holds it with Ctrl, such as `ctrl-c`.
    - A capital Latin letter is written `shift-g`, since `G` alone is refused.
    - Put a punctuation key in quotes, such as `['#']`, since YAML reads some of them as syntax.

    A terminal sends some keys as others, so these are refused:

    - `ctrl-shift-g`, `ctrl-i` and `ctrl-m`: a terminal sends Ctrl+Shift+G as Ctrl+G, Ctrl+I as Tab and Ctrl+M as Enter.
    - `enter`, `tab`, `backspace` and `esc` held with Ctrl, and `esc` held with Alt: a terminal sends them as the key alone.

## Other keyboard layouts

The keys work with any of these layouts on, so you don't need to switch to a Latin one:

Russian, Ukrainian, Belarusian, Greek, Hebrew, Georgian, Armenian, Arabic, Thai, Hindi, Bangla, Gujarati, Tamil, Telugu, Kannada, Malayalam, Odia, Punjabi (Gurmukhi), Sinhala, Khmer, Lao, Burmese, Amharic, Tibetan, Dhivehi, Japanese kana and Cherokee.

A letter of one of these layouts runs the action of the Latin key in its place, and answers a question as that key would.

??? note "Keys that run nothing, or another action"

    - A key that types ASCII punctuation on a layout runs nothing there, such as `q` on Greek and Hebrew, where `Esc` still quits, and `Z` on Arabic and Thai.
    - A key that types no letter runs nothing either: `y` on Tamil, so answer yes there from a Latin layout, `z` and `Z` on Odia, `a`, `A` and `u` on Amharic, and `G` on Bangla, whose `।` other layouts type on `>`.
    - On Japanese kana, `G`, `A` and `S` type the same letter as `g`, `a` and `s`, and so does `A` on Lao, so there they run the action of the lowercase key.
    - On the Belarusian layout, `і` runs the action of `s`, its place on the Ukrainian layout, not of `b`.
    - The macOS Ukrainian layout swaps `и` and `і`, so there the key in the place of `s` runs the action of `b`, and the other way round.

### Add your layout

Some layouts put the same letters in other places:

- Bulgarian, Macedonian, Serbian and Mongolian put Cyrillic letters in other places, so until you add your layout their letters run the Russian key. On them `н`, which sits on `y` in Russian, answers yes to a question.
- Persian, Urdu and Uyghur put Arabic letters in other places, and Nepali puts Devanagari letters elsewhere than Hindi.
- Other variants of a built-in layout, such as Bangla Probhat or a phonetic one, do the same.

Until you add your layout, their letters run the key of the built-in one. Add it as a `layouts` section in `config.yaml`, each letter beside the Latin key in its place, lower and upper case. Your layouts come before the built-in ones. This one moves three letters of the Bulgarian layout, `щ` on `y` among them, so it answers yes:

```yaml
layouts:
  - letters: "нНкКщЩ"
    keys: "kKuUyY"
```
