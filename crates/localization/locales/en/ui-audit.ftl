### The Aud workspace's chrome: the Issues tab, the Inspector's finding and
### profile views, and the toolbar's findings count. What a check, a severity or a
### measured value is called is `labels-audit.ftl`'s, shared with `review3d-cli`.

## The Issues tab

ui-audit-profile-row = Profile: { $name }
    .description = The rules and limits the model is checked against. Click to see and
        change them in the Inspector.
ui-audit-copy-summary = Copy summary
    .description = Copies a short text summary of the findings, ready to paste into a
        ticket or a chat.
ui-audit-save-report = Save report...
    .description = Saves every finding to a JSON file a pipeline can read. Faces and
        points are numbered the way your modelling program numbers them.
ui-audit-group-by-check = By check
    .description = Lists each check, then the parts that fail it.
ui-audit-group-by-object = By object
    .description = Lists each part, then the checks it fails.
ui-audit-show-passed = Show passed
    .description = Also lists the checks that found nothing, and the ones that did not
        run, so you can see everything that was checked.
ui-audit-running = Checking the model...
ui-audit-no-model = Open a model to check it.
ui-audit-all-clear = Nothing to report.
    .description = Every check that ran passed. Turn on Show passed to see them.
ui-audit-scene-group = Whole file
ui-audit-row-count = { $count }
ui-audit-not-evaluated = Not checked

## Severities, statuses and why a check did not run

ui-audit-status-passed = Passed

## The toolbar's findings count

ui-audit-bubble = Audit: { $errors ->
        [one] One error
       *[other] { $errors } errors
    }, { $warnings ->
        [one] one warning
       *[other] { $warnings } warnings
    }
ui-audit-bubble-running = Audit: checking the model...
ui-audit-bubble-running-text = ...

## Diagnostic views and their legend

ui-audit-view-unsupported = This graphics adapter cannot draw the overdraw views: they
    need to blend into a half-float target.
ui-audit-see-also = See also
ui-audit-legend-overdraw = Surfaces per pixel
ui-audit-legend-quad-overdraw = Shading per visible pixel
ui-audit-legend-texel-target = Target: { $value }
ui-audit-legend-texel-size = Tex size: { $size }
ui-audit-legend-uv-stretch = UV stretch (longer side to shorter)
ui-audit-legend-triangle = Triangle size at full screen
ui-audit-legend-dense = denser
ui-audit-legend-coarse = coarser

## The Inspector: a finding

ui-audit-measured = Measured
ui-audit-limit = Limit
ui-audit-profile = Profile
ui-audit-what = What this checks
ui-audit-why = Why it matters
ui-audit-fix = How to fix it
# The button under "How to fix it", for a finding the Opt workspace has an
# operation for: { $operation } is that operation's name, as Opt lists it.
ui-audit-fix-in-opt = Add { $operation } in Opt
ui-audit-fix-in-opt-description = Goes to the Opt workspace with this operation added and its
    settings open, so you can try it on the model. The file you opened stays as it is:
    export from Opt to save the result.
# The same button when the operation is already in the list.
ui-audit-fix-in-opt-listed = Show { $operation } in Opt
ui-audit-fix-in-opt-listed-description = This operation is already in the Opt workspace's
    list. Goes there and opens its settings.
ui-audit-objects = Parts
    .description = Click a part to show only its problems.
ui-audit-scene-wide = The whole file
ui-audit-truncated = Showing the first { $shown } of { $total }.
ui-audit-summary-heading = Summary
ui-audit-summary-errors = Errors
ui-audit-summary-warnings = Warnings
ui-audit-summary-info = Info
ui-audit-summary-passed = Passed
ui-audit-summary-not-evaluated = Not checked
ui-audit-summary-time = Time
ui-audit-summary-hint = Pick a finding in the Issues list to see it on the model.

## The Inspector: the profile

ui-audit-profile-heading = Audit profile
ui-audit-profile-engine = Target engine
    .description = The engine the model is going to. Picking one loads its values for every
        check, and each finding then explains why it matters in that engine.
# Asked when the profile has changes of the user's own; the two buttons below answer it.
ui-audit-engine-question = Switch to { $engine }?
ui-audit-engine-question-body = You have changed some settings in this profile. Keep them
    and take { $engine }'s values for the rest, or replace everything with { $engine }'s
    values?
ui-audit-engine-keep-changes = Keep my changes
ui-audit-engine-replace-changes = Replace my changes
ui-audit-profile-reset = Reset to { $engine }
    .description = Replaces every setting with the built-in values for this engine.
ui-audit-profile-save = Save profile...
    .description = Saves this profile to a file you can share, so a team checks every model
        the same way. The file's name becomes the profile's name. The review3d-cli command
        can check whole folders against it.
ui-audit-profile-load = Load profile...
    .description = Replaces this profile with one from a file.
# The tooltips of Copy review3d-cli command (common-copy-command).
ui-audit-command-ready = Copies a command that checks this model against this profile
    without opening 3D Review. Paste it into a terminal, or use it in a script.
ui-audit-command-unsaved = Copies a command that checks this model against this profile
    without opening 3D Review. The command reads the profile from a file, so you choose
    where to save it first.
ui-audit-command-not-yet = Open a model first.
ui-audit-category-enabled = All checks in this category
    .description = Turns every check in this category on or off. A dash means some of
        them are on and some are off.
ui-audit-rule-enabled = Check
    .description = Whether this check runs.
ui-audit-rule-severity = Severity
    .description = How serious a failure of this check is. Info findings are not counted on
        the toolbar.
ui-audit-pattern-hint = Patterns, separated by commas (SM_*, *_LOD?)
ui-audit-pattern-invalid = Not a valid pattern

## Values

ui-audit-value-milliseconds = { $value } ms
