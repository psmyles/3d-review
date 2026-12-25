### The toolbar's tool buttons. Each is icon-only, so its tooltip is the only
### place its name appears - which is why every one of these carries a
### `.description` paragraph as well.
###
### "Right-click for options" is deliberately *not* repeated in each message: the
### `Tip` builder appends it once, so it is translated once.

## The menu

ui-toolbar-menu = Menu
    .description = Opens and closes files, sets whether your tool settings are kept for
        next time, shows the viewer's log, and leads to the manual, updates and the
        project's pages.

# The four submenus.
ui-toolbar-menu-file = File
ui-toolbar-menu-preferences = Preferences
ui-toolbar-menu-debug = Debug
ui-toolbar-menu-help = Help

ui-toolbar-menu-open-file = Open File...
ui-toolbar-menu-open-file-shortcut = { $modifier }+O
ui-toolbar-menu-add-animations = Add Animations...
    .description = Adds animation files to the model on screen, so their clips play on it.
        Each file is matched to the model by its bone and blend shape names; a file that
        matches nothing is not loaded.
ui-toolbar-menu-open-recent = Open Recent
ui-toolbar-menu-clear-recent-files = Clear Recent Files
ui-toolbar-menu-export = Export...
    .description = Saves the model as the Opt workspace's operations leave it, to an FBX or
        glb file. Goes to that workspace and its export settings, and asks where to save if
        the result is ready.
ui-toolbar-menu-close-file = Close File
ui-toolbar-menu-close-file-shortcut = { $modifier }+N
ui-toolbar-menu-exit = Exit
ui-toolbar-menu-exit-shortcut = { $modifier }+W

ui-toolbar-menu-remember-settings = Remember Settings
    .description = When this is ticked, the choices you make in the tools' options windows,
        such as colors, sizes, the environment and the ambient occlusion settings, are kept
        and come back the next time you start the viewer.

ui-toolbar-menu-colliders = Colliders...
    .description = Opens the Colliders options: how collision meshes are drawn and which
        names mark one. It opens whatever is loaded, so names can be added for a model
        whose collision meshes go by others - the toolbar's Colliders button only appears
        once a part's name matches.
ui-toolbar-menu-reload-changed-files = Reload Changed Files
    .description = When this is ticked, the model is opened again when its file changes on
        disk, so a new export from your modelling program shows at once. The view, the
        workspace and its settings stay as they were.

ui-toolbar-menu-view-log = View Log
    .description = Opens a window listing what the viewer has reported since it started:
        files opened, how long they took, warnings and errors. The same lines are saved to
        a file for the rest of the day, which is useful to attach to a bug report.

ui-toolbar-menu-tracy-profiler = Tracy Profiler
    .description = For developers measuring the viewer's performance. When this is ticked, the
        viewer starts with the Tracy profiler enabled, as if it had been launched with
        --tracy, and a Tracy window can connect to it. It takes effect the next time you
        start the viewer.

ui-toolbar-menu-about = About
ui-toolbar-menu-documentation = Documentation
ui-toolbar-menu-check-for-updates = Check for Updates
ui-toolbar-menu-report-issue = Report an Issue
ui-toolbar-menu-credits = Credits

## The workspace buttons

# The full names of the five workspaces, whose buttons have room for only "3D", "UV",
# "Tex", "Opt" and "Aud" (`ui-enums-workspace-*`). They are also the items of the Mac
# menu bar's Workspace menu.
ui-toolbar-workspace-3d = 3D
    .description = Look at the model itself: turn it around, change how it is lit and
        drawn, check its materials and play its animations.
ui-toolbar-workspace-uv = UV
    .description = Look at the texture layout, the flat map that says which part of a
        picture goes on which part of the model.
ui-toolbar-workspace-texture = Texture
    .description = Look at the texture images themselves, one at a time and up close.
ui-toolbar-workspace-opt = Optimization
    .description = Make the model lighter for a game to draw, with a view of before and
        after side by side.
ui-toolbar-workspace-aud = Audit
    .description = Check the model for problems before it goes to an engine, and see where
        they are. The number on the button is how many checks it fails, not counting the
        ones that are only Info.

## Shading modes

ui-toolbar-wireframe-only = Wireframe Only
    .description = Shows just the lines that make up the model, with nothing filled in.
        Think of it as looking at the model's skeleton of edges.
ui-toolbar-unlit = Unlit
    .description = Shows the model's colors with no lighting at all. This is handy when you
        want to see the plain painted colors without shadows or shine getting in the way.
ui-toolbar-shaded = Shaded
    .description = Shows the model with realistic lighting, the way a game would draw it.
        This is the normal view, and the closest to what a game engine will show you.

ui-toolbar-show-wireframe = Show Wireframe
    .description = Draws the model's edges on top of the filled surface. Edges that are
        hidden behind the model stay hidden, just like the surface they sit on.
ui-toolbar-backface-rendering = Backface Rendering
    .description = Every face of a model has a front and a back. With this off, the back
        sides are not drawn, which is a quick way to spot faces that are pointing the
        wrong way. With this on, both sides are drawn.

## Active material

ui-toolbar-source-material = Source Material
    .description = Shows the materials that came with the file, plus any changes you made in
        the Inspector. Click again to switch between Source, Standard and Unique.
ui-toolbar-uv-checker = UV Checker
    .description = Covers the model in a checkerboard pattern. This is the quickest way to
        see whether a texture would look stretched, mirrored, or blurrier in some places
        than others.
ui-toolbar-vertex-colors = Vertex Colors
    .description = Shows the colors that are stored on the model's points, instead of the
        material. You can look at the color, the alpha (see-through) value, or both.
ui-toolbar-buffers = Buffers
    .description = Shows one ingredient of the shading at a time, such as just the color or
        just the normal map, with no lighting added. Click again to move to the next one.
ui-toolbar-skin-weights = Skin Weights
    .description = Shows a heat map of how strongly the chosen bones pull on each part of
        the model. Pick some bones in the Outliner's Scene tab first.

## Debug overlays

ui-toolbar-bounding-box = Bounding Box
    .description = Draws a box that just fits around the model, with its size written on
        the edges. The labels hide behind the model when they should.
ui-toolbar-face-normals = Face Normals
    .description = Draws one short line sticking out of each face, showing which way the
        face is pointing. This is the fastest way to find faces that are flipped inside
        out.
ui-toolbar-vertex-normals = Vertex Normals
    .description = Draws one short line at each point of the model, showing the direction
        used for smooth shading. Helpful when a surface looks oddly shaded and you want to
        know why.
ui-toolbar-uv-seams = UV Seams
    .description = Highlights every edge where the texture layout is cut. Each of these
        cuts makes the game store an extra copy of a point, so fewer is usually better.
ui-toolbar-skeleton = Skeleton
    .description = Draws the bones inside a rigged model, with small markers at the joints.
        It follows the animation as it plays.
ui-toolbar-colliders = Colliders
    .description = Shows or hides the collision meshes: the simple shapes a game uses for
        physics rather than to show, picked out by their names. How they are drawn, and
        which names mark one, are in its options.

## Display

ui-toolbar-grid = Grid
    .description = Shows the floor grid with its axis lines, so you can tell which way is
        up and how big the model is.
ui-toolbar-axis-gizmo = Axis Gizmo
    .description = Shows the small direction marker in the corner. Click one of its arms to
        turn the camera to look straight down that axis.
ui-toolbar-pivot = Pivot
    .description = Shows a marker at the model's own center point, the spot it rotates
        around.
ui-toolbar-select-tool = Select
    .description = Switches the left mouse button between turning the camera and
        picking what it is over. Dragging still turns the camera either way - only
        a click that does not move selects.

ui-toolbar-side-panels = Outliner & Inspector
    .description = Shows or hides the two side panels: the list of parts on the left and
        the details on the right.
ui-toolbar-help = Help
    .description = Opens the manual. You can also press F1 to open the page for whatever
        your mouse is pointing at.

## Camera

ui-toolbar-perspective = Perspective camera
    .description = You are looking through a camera that works like your eyes, where far
        things look smaller. Click to switch to a flat, technical-drawing style view,
        which is handy for checking whether two edges are really parallel.
ui-toolbar-orthographic = Orthographic camera
    .description = You are looking through a flat, technical-drawing style camera, where
        size does not change with distance. Click to switch back to the natural view.
# Two more lines in the tooltip of either camera.
ui-toolbar-camera-frame = Press { $key } to bring the model, or the part you selected, into
    view.
ui-toolbar-camera-fly = To fly around, hold the right mouse button and use W, A, S, D, Q and
    E.

## UV workspace

ui-toolbar-uv-wire = UV Wire
    .description = Shows only the outlines of the texture layout.
ui-toolbar-uv-shaded = UV Shaded
    .description = Fills in each piece of the texture layout as a solid shape.
ui-toolbar-uv-islands = UV Islands
    .description = Gives each separate piece of the layout its own color, so pieces that
        overlap or got lost stand out right away.

## Groups of buttons folded into one

# While the window is too narrow for every button, a group of them is folded into
# one, which opens the group when it is clicked. These name the group and what is in
# it, by the names above.
ui-toolbar-folded-shading = Shading
    .description = Holds Wireframe Only, Unlit, Shaded and Backface Rendering.
ui-toolbar-folded-material = Material
    .description = Holds Source Material, UV Checker, Vertex Colors and Buffers, and Skin
        Weights for a model that has them.
ui-toolbar-folded-geometry = Normals and UV Seams
    .description = Holds Face Normals, Vertex Normals and UV Seams.
ui-toolbar-folded-views = Diagnostic Views
    .description = Holds the density, UV stretch and overdraw views.
ui-toolbar-folded-display = Display
    .description = Holds Bounding Box, Pivot, Axis Gizmo and Grid, and Skeleton and
        Colliders for a model that has them.

## Suffixes appended to a tool's tooltip

# Appended to each folded group's.
ui-toolbar-folded = Click to open them. A wider window shows them side by side.

# Appended to a tool whose right-click opens an options panel.
ui-toolbar-has-options = Right-click for options.
# Appended to a tool whose left-click cycles through several values.
ui-toolbar-cycles = Click again to cycle.
# Appended to a button a key does the same as. $keys is that key, or the chord below.
ui-toolbar-shortcut = Shortcut: { $keys }
# The key above Tab or beside the left Shift, whose mark alone is easy to miss.
ui-toolbar-key-backtick = ` (backtick)
# A key pressed while the platform's own modifier is held, such as "Ctrl+1".
ui-toolbar-chord = { $modifier }+{ $key }

## Why a viewport tool is greyed out: another view on screen overrides it

# $view is the view drawn in place of everything else, such as "Overdraw".
ui-toolbar-overridden-replaced = Has no effect while { $view } is on: it replaces the whole
    view.
ui-toolbar-overridden-no-surface = Has no effect in Wireframe Only shading, which draws no
    surface.
ui-toolbar-overridden-edges-drawn = Wireframe Only shading already draws every edge.
# $view is the flat view on screen, such as "Buffers" or "Texel density".
ui-toolbar-overridden-flat = Has no effect while { $view } is on: it shows its values as they
    are, without lighting, tone mapping or ambient occlusion.
ui-toolbar-overridden-unlit = Has no effect in Unlit shading, which uses no lighting.
ui-toolbar-overridden-skybox = Hidden by the environment, which is drawn as the background.
    Turn off Background in the Environment options to see it.
ui-toolbar-overridden-ibl-off = Has no effect while IBL is off, which draws nothing from the
    environment. Turn on IBL in the status bar to use it.
