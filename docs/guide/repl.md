# The interactive prompt

Run a script with `-i` to keep a prompt open after it finishes. The prompt sees the values of the script, so you can inspect and change them.

## Edit a live row

<!-- sample: transcript checkout -->

```text
$ fino -i crates/fino/examples/line-total/main.luau coffee
coffee 18.00
fino=> workspace.quantity = 6
fino=> rawequal(workspace, refresh(workspace))
true
fino=> workspace.total
27
```

The Luau prompt sees `workspace` from the entry, exported names such as `refresh`, the full `module` export table, and the entry's `ctx` and `argv`. Assign a global in the prompt to reuse it on later inputs. Tab completes live names, including exports and builtins, and directly stored table members after a dot. The prompt supports expressions, statements, multiline blocks, and inspection. Type `:help` to list the commands. Press Ctrl-D at an empty prompt to exit.

The prompt displays tables on one line using Luau notation. For example, `{"tea", price = 5}` keeps its positional value and named field. Sparse indices are explicit, as in `{1, [3] = 7}`. Nested tables and tables with more than 16 entries display as `{…}`.

A vector field displays as `_G.vector.create(x, y, z)`. The qualified name still works when a prompt variable or module export is named `vector`. Re-evaluating it assumes `_G` refers to the standard global table.

## Inspect and complete a live row

Start a script with `-i`, here the same line-total example. An executable from `fino build` opens the prompt with `FINO_REPL=1`, as in `FINO_REPL=1 ./line-total coffee`. Inspection reads the fields on the row returned by `main`.

<!-- sample: transcript checkout -->

```text
$ fino -i crates/fino/examples/line-total/main.luau coffee
coffee 18.00
fino=> :inspect workspace
table
  label = "coffee"
  price = 5
  quantity = 4
  total = 18
fino=> workspace.note = "fresh"
```

In the same terminal, type `workspace.` and press **Tab** once. The choices include `workspace.label`, `workspace.note`, `workspace.price`, `workspace.quantity` and `workspace.total`. Now type `no` and press **Tab** to complete `workspace.note`. Press **Enter** to read `"fresh"`. Assigning `nil` to the field removes it from the next completion. For a large table, type the first letters of the field name to narrow the choices. Inspection shows the stored fields, including nested tables and functions as type markers. Tab suggests string keys you can write as Luau field expressions.

Programs can use the same prompt over pipes. [Local REPL protocol](../local-repl.md)
