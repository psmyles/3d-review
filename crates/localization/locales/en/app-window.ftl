### The window title and the boxes `main` raises once the event loop is over.

# The title bar with a model open: the file, then the product name.
app-window-title-with-model = { $file } - { $product }

app-window-fatal-title = { $product }
# The diagnostic is appended after each of these, verbatim: it is what a bug report
# quotes, so it stays as the library wrote it.
app-window-startup-failed = { $product } couldn't start.
app-window-device-lost = The connection to the graphics card was lost, so { $product } had to close. Please open it again. If this keeps happening, try updating your graphics driver.
