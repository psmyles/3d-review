### Strings more than one crate shows, or that appear in many places.
###
### Every id in this file starts with `common-`; the generator turns that into
### `keys::common::*` in whichever crate asks for the `common-` prefix.

# The platform's own file-command modifier, as the chrome names it. `app`'s
# `shortcuts::primary_held` is the dispatch side of the same decision (D10); this
# is only what the UI calls the key. Two messages rather than one with a variant,
# because a translation may want to keep "Cmd" untranslated while translating
# "Ctrl", or the reverse.
common-modifier-ctrl = Ctrl
common-modifier-cmd = Cmd

common-reset-all = Reset all
    .description = Puts every setting in this panel back to how it started.

common-help = Help
common-help-open = Open the manual page for this tool.
common-learn-more = Learn more

# One of a model's UV sets in a dropdown, by its place in the file and its name, and
# the place after its last, where an unwrap can add one.
common-uv-set = { $index }: { $name }
common-uv-set-new = { $index }: new set

common-copied = Copied to clipboard

# The button that stops the job a Working card describes, and the one that leaves a
# question without changing anything.
common-cancel = Cancel
# In the Opt list and the audit's profile. The second is the same button while a
# click first asks where to save a file.
common-copy-command = Copy review3d-cli command
common-copy-command-asks = Copy review3d-cli command...
