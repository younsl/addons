# ASG Scaling

Lists Auto Scaling groups across regions and changes the minimum, maximum, and desired capacity of one or many at once. Start `ij`, press `Tab`, and choose ASG Scaling.

## Changing capacity

1. Select groups with `Space`, or all of them with `a`.
2. Press `s`, then `2` or `3` to multiply all three values, or `v` to type them.
3. Check the preview, type `yes`, and press `Enter`.

`Esc` goes back at every step before that, and nothing is sent to AWS until you confirm.

## Key bindings

| Key | Action |
|-----|--------|
| Type text | Filter the list |
| `Up` / `Down`, `Ctrl+P` / `Ctrl+N` | Move the cursor |
| `Left` / `Right`, `Page Up` / `Page Down` | Move by a page |
| `Space` | Select or clear one group |
| `a` | Select or clear all |
| `o` | Change the sort order |
| `s` | Open the scale menu |
| `Ctrl+U` | Clear the query |
| `q`, `Esc` | Quit, or clear the query first |

The letter shortcuts work only while the query is empty. With a query they are typed into it.

## Conclusion

Select, scale, read the preview, and type `yes`. An autoscaler that manages the same group can change the values again.
