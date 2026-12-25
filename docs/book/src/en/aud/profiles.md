# Profiles

A profile is the set of rules a model is checked against: which checks run,
how serious each one is, and their limits. There are three built in, one per
target: **Unity**, **Unreal** and **Generic**. They share their limits - four
bones per point, 80 bones per mesh, 1024 texture pixels per meter on a
1024-pixel texture, 200,000 triangles per object and 2 million in the file, 32
draw calls, 4 materials per mesh - and differ where the engines differ: Unreal
works in centimeters with Z up, Unity in meters with Y up, and each treats some
findings as more serious than the other does.

Click the **Profile** row at the top of the Issues list to open the profile in
the Inspector. Every change you make there re-checks the model at once; a check
whose settings did not change is not run again. Changes can be undone with
`Ctrl+Z` (`Cmd+Z` on a Mac).

**Target engine** picks which of the three the profile starts from, and loads that
engine's values. If you have changed any settings, the viewer first asks what to do
with them: **Keep my changes** leaves the settings you changed as they are and takes
the new engine's values for all the others; **Replace my changes** takes the new
engine's values for everything.

The checks are grouped by category. The tick box at the right of a category's
heading turns every check in it on or off at once; it shows a dash when some of
them are on and some are off.

The profile you used last is remembered and used again the next time you start
the viewer.

## Sharing a profile

**Save profile** writes the profile to a small file. The name you give the file
is the profile's name: it is what the Issues list shows from then on. A team that
checks every model against the same file gets the same findings. **Load profile**
replaces the current profile with one from a file.

To check a whole folder of models against a profile, use **Copy review3d-cli
command** and run it from a terminal: see
[The command line tool](../command-line.md).

The file is a plain JSON document. Values outside what the editor allows are
brought back into range when it is loaded, and checks a newer viewer added are
simply skipped, so a profile can be edited by hand. A file written by hand needs
only the checks it changes; the rest are its engine's. A `note` written on a
check - Asset Check shows it to the artist beside that check's findings - is kept
when the profile is loaded and saved again here, although the Inspector does not
show it.

**Reset** puts every setting back to the built-in values for the profile's
engine.
