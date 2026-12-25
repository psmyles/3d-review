### Native file-dialog titles and filter names.
###
### These reach the OS dialog rather than our own chrome, but they are still text
### the user reads, so they live in the catalog like everything else.

app-dialogs-open-model = Open Model
app-dialogs-add-animations = Add Animations
app-dialogs-import-textures = Import Textures
app-dialogs-export-mesh = Export optimized mesh
app-dialogs-save-preset = Save optimization preset
app-dialogs-load-preset = Load optimization preset
app-dialogs-save-audit-profile = Save audit profile
app-dialogs-load-audit-profile = Load audit profile
app-dialogs-save-audit-report = Save audit report
app-dialogs-load-palette = Load palette

# The reason the system's administrator password prompt gives when installing the
# command-line tool needs one (macOS).
app-dialogs-install-cli-prompt = { $product } wants to install the { $command } command in { $folder }.

# Filter names in the dialog's file-type dropdown.
app-dialogs-filter-models = Models
app-dialogs-filter-fbx = FBX
app-dialogs-filter-gltf = glTF
app-dialogs-filter-glb = glb (binary glTF)
app-dialogs-filter-image = Image
app-dialogs-filter-preset = Optimization preset
app-dialogs-filter-audit-profile = Audit profile
app-dialogs-filter-audit-report = Audit report
app-dialogs-filter-palette = Palette (JSON or PNG)

# Default file name offered when saving a preset.
app-dialogs-preset-file-name = optimization-preset.json
# Default file name offered when saving an audit profile.
app-dialogs-audit-profile-file-name = audit-profile.json
# The suffix after the model's name in the audit report's default file name.
app-dialogs-audit-report-file-name = { $model }-audit.json
# The export dialog's default file name, without its extension: after the model's
# name, so the export does not take the model's own place.
app-dialogs-export-file-name-for = { $model }_opt
# The same when the model has no name of its own.
app-dialogs-export-file-name = optimized

# Asked before an export replaces a file that is open in the viewer. Windows' own
# message box labels its buttons OK and Cancel, so the text names Cancel only.
app-dialogs-replace-open-file = Replace the file you have open?
app-dialogs-replace-open-file-detail =
    { $file } is open in the viewer. Exporting here replaces it with the optimized
    model, and the original file is gone.
app-dialogs-replace-open-file-advice =
    The viewer goes on showing the original until you open the file again. To keep
    both, choose Cancel and export under another name.
app-dialogs-replace-open-file-go = Replace
app-dialogs-replace-open-file-cancel = Cancel
