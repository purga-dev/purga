# Tree

Run `purga` with no command in a terminal. It scans and shows what it found as a tree: each target with its risk and size, and the items inside it.

1. `space` checks a row.
2. `enter` shows what the checked items will do.
3. `y` cleans them.

`?` lists every key, and everything the scan held back with its reason, such as a target whose owner is running, or an item too new to clean. The header counts the targets left out of the tree.

Checking a `protected` target asks you to confirm it first. So does checking a whole entity that holds an `unsafe` target not checked yet.

By default `q` or `ctrl-c` quits. While a clean runs, the same keys stop it once the item running now ends, and every item after it stays untouched.

## Mouse

- The wheel moves the cursor.
- A click on a row checks it.
- A double click, or a click on its arrow, opens or closes the row.
- To select text, most terminals ask you to hold `Shift` while you drag.

[Keys](keys.md) lists every key and how to change them.
