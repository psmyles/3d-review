; Inno Setup script for 3D Review.
;
; Do not run this directly — invoke packaging\build-windows-installer.ps1, which builds
; the programs product.json lists into target\package-windows, with the starter presets,
; and passes the rest of that file (the canonical source of product identity) as the /D
; defines below. Defaults are provided so the script can also be opened standalone in
; the Inno Setup IDE for editing.
;
; Requires Inno Setup 6 (ISCC.exe). https://jrsoftware.org/isdl.php

#ifndef MyAppName
  #define MyAppName "3D Review"
#endif
#ifndef MyAppVersion
  #define MyAppVersion "0.0.0"
#endif
#ifndef MyAppPublisher
  #define MyAppPublisher "Chandan Singh"
#endif
#ifndef MyAppExe
  #define MyAppExe "3d-review.exe"
#endif
; The installer's name without ".exe": product.json's update.asset, the one name
; every release carries, which installed copies update themselves from.
#ifndef MyOutputBase
  #define MyOutputBase "3d-review-setup-windows-x64"
#endif
#ifndef MyAppUrl
  #define MyAppUrl "https://github.com/psmyles/3d-review"
#endif
; The Explorer shell extension (crates\shell-windows): product.json's
; shellExtension. The GUIDs come without their braces, because Inno reads a "{" in
; a value as the start of a constant; each use below writes "{{" for the brace.
#ifndef MyShellDll
  #define MyShellDll "3d-review-shell.dll"
#endif
#ifndef MyThumbnailGuid
  #define MyThumbnailGuid "2B5CBA72-DC44-464E-AEFD-DEBD0A3F8066"
#endif
#ifndef MyPreviewGuid
  #define MyPreviewGuid "D0953A88-C253-4DD5-B547-AD9B2E5471CA"
#endif
#ifndef MyPreviewAppGuid
  #define MyPreviewAppGuid "9D74B0F7-5CA1-4539-B0A1-AE72A382E283"
#endif
; The shell's own slots a handler registers under: IThumbnailProvider and
; IPreviewHandler.
#define ThumbnailSlot "e357fccd-a995-4576-b01f-234630154e96"
#define PreviewSlot "8895b1c6-b41f-4c1c-a562-0d564250836f"

[Setup]
; A stable GUID keeps upgrades/uninstall tied to the same app across versions.
AppId={{B6F4B0E9-2E1B-4C3A-9D2F-3D5E7A1C0F42}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppUrl}
AppSupportURL={#MyAppUrl}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
; Per-user only (no elevation), like Fire and Launcher. 3D Review updates itself by
; running this Setup silently from its own folder (app-update): an all-users install
; would need an administrator for every update, and the "only for me or all users?"
; question can't be answered from the command line, so a silent update could hang
; on it. An earlier all-users install stops Setup with a message (InitializeSetup).
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename={#MyOutputBase}
SetupIconFile=..\assets\icons\application-logo.ico
UninstallDisplayIcon={app}\{#MyAppExe}
UninstallDisplayName={#MyAppName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; The "addtopath" task edits the user's PATH: this is what has Setup (and the
; uninstaller) tell open Explorer windows and terminals started from them to
; reload it, rather than leave the change unseen until the next sign-in.
ChangesEnvironment=yes
; The "shellext" task registers a thumbnail provider and a preview handler for
; each file type: this has Explorer re-read the associations, so a folder already
; open picks them up without a sign-out.
ChangesAssociations=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "associate"; GroupDescription: "File associations:"; \
  Description: "Associate .fbx, .glb and .gltf files with {#MyAppName}"
Name: "shellext"; GroupDescription: "File associations:"; \
  Description: "Show thumbnails and previews of these files in File Explorer"
Name: "addtopath"; GroupDescription: "Command line:"; \
  Description: "Add {#MyAppName} to my PATH, so ""review3d-cli"" runs from any terminal"; \
  Flags: unchecked
Name: "desktopicon"; GroupDescription: "Additional icons:"; \
  Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
; Every program product.json lists for Windows, as build-windows-installer.ps1
; gathered them:
;   - the viewer. It carries almost everything: toolbar/window icons, the baked
;     lighting maps, the message catalogs and every manual page's *text* are all
;     include_bytes!-embedded;
;   - review3d-cli.exe, the console tool (docs\cli.md): the Opt and Aud workspaces
;     for scripts, pipelines and Launcher. Beside the viewer, so anything that finds
;     the install through its Uninstall key's InstallLocation finds this too;
;   - review3d-render.exe, the engine behind `review3d-cli render`, which looks for
;     it beside itself;
;   - review3d-update.exe, the updater (crates\update, on app-update). The viewer
;     starts it at launch, and it installs newer GitHub releases in the background by
;     running this Setup silently, after renaming every installed file to .old so
;     none is in use.
Source: "..\target\package-windows\*.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\package-windows\presets\*.json"; DestDir: "{app}\presets"; Flags: ignoreversion
; The manual's images are the one exception (invariant 12): embedding
; screenshots would put megabytes in a binary whose startup time is a feature.
; An install without them still shows every page — each image renders as its
; alt text — which is why this entry is allowed to find nothing.
Source: "..\docs\book\src\en\images\*"; DestDir: "{app}\docs\en\images"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist
; The Explorer shell extension: a COM DLL Explorer loads into its COM Surrogate
; (thumbnails) and into a prevhost.exe of its own (the preview pane). Built with
; the release-shell profile, which unwinds on panic rather than aborting a process
; Explorer owns. A surrogate holding the old copy is closed by Setup's Restart
; Manager pass on an upgrade; Explorer starts a new one on demand. (An update by
; review3d-update meets none of this: it renames every installed file first.)
Source: "..\target\release-shell\review_shell.dll"; DestDir: "{app}"; DestName: "{#MyShellDll}"; \
  Flags: ignoreversion; Tasks: shellext
; --- license notices ---------------------------------------------------------
; The exe is statically linked, so it contains code from every project listed in
; docs\THIRD-PARTY-NOTICES.md. Their licenses require the notices to travel with
; the binary, so a user who only ever runs Setup.exe still receives them. Not
; optional and not behind a task: dropping these makes the installed copy
; non-compliant. build-windows-installer.ps1 fails before ISCC if one is missing.
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\docs\THIRD-PARTY-NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\docs\CREDITS.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\licenses\*.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
; No external tools to ship: every texture is decoded in-process by fire-decode
; (psd_sdk, libheif and the pure-Rust decoders, statically linked) — the old
; bundled ImageMagick CLI is gone.

[InstallDelete]
; The console tool was review-cli.exe up to 0.8.0, and 3d-review-cli.exe in 0.9.0's
; pre-release builds. An upgrade only overwrites the files it ships, so an old name
; would linger beside review3d-cli.exe.
Type: files; Name: "{app}\review-cli.exe"
Type: files; Name: "{app}\3d-review-cli.exe"

[UninstallDelete]
; What the viewer and its updater write beside the viewer, which Setup didn't
; install: this computer's settings (system.toml), the updater's log, state,
; journal and lock, and the previous version's files an update renamed to .old
; (or copied to .bak) that were still in use when it finished.
Type: files; Name: "{app}\system.toml"
Type: files; Name: "{app}\update.log"
Type: files; Name: "{app}\update-state.txt"
Type: files; Name: "{app}\update-journal.txt"
Type: files; Name: "{app}\update.lock"
Type: files; Name: "{app}\*.old"
Type: files; Name: "{app}\*.bak"

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExe}"
Name: "{group}\Uninstall {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExe}"; Tasks: desktopicon

[Registry]
; Register a ProgID for each file type and add it to the extension's Open-With list
; instead of hijacking the user's existing default handler. HKA resolves to HKCU, the
; install being per-user. uninsdeletekey removes these on uninstall.
;
; The types are product.json's fileTypes, written out: a type added there needs its
; entries here, below under the shell extension, and in RemoveShellExtensionSlots.
; xtask\tests\file_types.rs fails until it has them.
Root: HKA; Subkey: "Software\Classes\3DReview.fbx"; ValueType: string; ValueName: ""; \
  ValueData: "FBX 3D Model"; Flags: uninsdeletekey; Tasks: associate
Root: HKA; Subkey: "Software\Classes\3DReview.fbx\DefaultIcon"; ValueType: string; ValueName: ""; \
  ValueData: "{app}\{#MyAppExe},0"; Tasks: associate
Root: HKA; Subkey: "Software\Classes\3DReview.fbx\shell\open\command"; ValueType: string; ValueName: ""; \
  ValueData: """{app}\{#MyAppExe}"" ""%1"""; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.fbx\OpenWithProgIds"; ValueType: string; ValueName: "3DReview.fbx"; \
  ValueData: ""; Flags: uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\3DReview.glb"; ValueType: string; ValueName: ""; \
  ValueData: "GLB 3D Model"; Flags: uninsdeletekey; Tasks: associate
Root: HKA; Subkey: "Software\Classes\3DReview.glb\DefaultIcon"; ValueType: string; ValueName: ""; \
  ValueData: "{app}\{#MyAppExe},0"; Tasks: associate
Root: HKA; Subkey: "Software\Classes\3DReview.glb\shell\open\command"; ValueType: string; ValueName: ""; \
  ValueData: """{app}\{#MyAppExe}"" ""%1"""; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.glb\OpenWithProgIds"; ValueType: string; ValueName: "3DReview.glb"; \
  ValueData: ""; Flags: uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\3DReview.gltf"; ValueType: string; ValueName: ""; \
  ValueData: "glTF 3D Model"; Flags: uninsdeletekey; Tasks: associate
Root: HKA; Subkey: "Software\Classes\3DReview.gltf\DefaultIcon"; ValueType: string; ValueName: ""; \
  ValueData: "{app}\{#MyAppExe},0"; Tasks: associate
Root: HKA; Subkey: "Software\Classes\3DReview.gltf\shell\open\command"; ValueType: string; ValueName: ""; \
  ValueData: """{app}\{#MyAppExe}"" ""%1"""; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.gltf\OpenWithProgIds"; ValueType: string; ValueName: "3DReview.gltf"; \
  ValueData: ""; Flags: uninsdeletevalue; Tasks: associate

; The shell extension (crates\shell-windows). scripts\register-shell.ps1 writes
; the same keys for a development build; keep the two in step.
;
; The thumbnail provider: Explorer runs it isolated in its COM Surrogate.
Root: HKA; Subkey: "Software\Classes\CLSID\{{{#MyThumbnailGuid}}"; ValueType: string; ValueName: ""; \
  ValueData: "{#MyAppName} Thumbnail Provider"; Flags: uninsdeletekey; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\CLSID\{{{#MyThumbnailGuid}}\InprocServer32"; ValueType: string; ValueName: ""; \
  ValueData: "{app}\{#MyShellDll}"; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\CLSID\{{{#MyThumbnailGuid}}\InprocServer32"; ValueType: string; \
  ValueName: "ThreadingModel"; ValueData: "Apartment"; Tasks: shellext
; The preview handler, in a prevhost.exe of its own AppID so it never shares a
; process with another vendor's handler.
Root: HKA; Subkey: "Software\Classes\CLSID\{{{#MyPreviewGuid}}"; ValueType: string; ValueName: ""; \
  ValueData: "{#MyAppName} Preview Handler"; Flags: uninsdeletekey; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\CLSID\{{{#MyPreviewGuid}}"; ValueType: string; ValueName: "DisplayName"; \
  ValueData: "{#MyAppName} Preview Handler"; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\CLSID\{{{#MyPreviewGuid}}"; ValueType: string; ValueName: "AppID"; \
  ValueData: "{{{#MyPreviewAppGuid}}"; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\CLSID\{{{#MyPreviewGuid}}\InprocServer32"; ValueType: string; ValueName: ""; \
  ValueData: "{app}\{#MyShellDll}"; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\CLSID\{{{#MyPreviewGuid}}\InprocServer32"; ValueType: string; \
  ValueName: "ThreadingModel"; ValueData: "Apartment"; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\AppID\{{{#MyPreviewAppGuid}}"; ValueType: expandsz; ValueName: "DllSurrogate"; \
  ValueData: "%SystemRoot%\system32\prevhost.exe"; Flags: uninsdeletekey; Tasks: shellext
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\PreviewHandlers"; ValueType: string; \
  ValueName: "{{{#MyPreviewGuid}}"; ValueData: "{#MyAppName} Preview Handler"; Flags: uninsdeletevalue; Tasks: shellext
; Both handlers under each extension (whoever the default app is) and under our
; ProgID for it (which Explorer looks under first when 3D Review is the default app).
; Not uninsdeletekey: another program may have owned the extension's slot before
; us, and the [Code] below removes each only while it still names our class.
Root: HKA; Subkey: "Software\Classes\.fbx\ShellEx\{{{#ThumbnailSlot}}"; ValueType: string; ValueName: ""; \
  ValueData: "{{{#MyThumbnailGuid}}"; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\.fbx\ShellEx\{{{#PreviewSlot}}"; ValueType: string; ValueName: ""; \
  ValueData: "{{{#MyPreviewGuid}}"; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\3DReview.fbx\ShellEx\{{{#ThumbnailSlot}}"; ValueType: string; ValueName: ""; \
  ValueData: "{{{#MyThumbnailGuid}}"; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\3DReview.fbx\ShellEx\{{{#PreviewSlot}}"; ValueType: string; ValueName: ""; \
  ValueData: "{{{#MyPreviewGuid}}"; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\.glb\ShellEx\{{{#ThumbnailSlot}}"; ValueType: string; ValueName: ""; \
  ValueData: "{{{#MyThumbnailGuid}}"; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\.glb\ShellEx\{{{#PreviewSlot}}"; ValueType: string; ValueName: ""; \
  ValueData: "{{{#MyPreviewGuid}}"; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\3DReview.glb\ShellEx\{{{#ThumbnailSlot}}"; ValueType: string; ValueName: ""; \
  ValueData: "{{{#MyThumbnailGuid}}"; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\3DReview.glb\ShellEx\{{{#PreviewSlot}}"; ValueType: string; ValueName: ""; \
  ValueData: "{{{#MyPreviewGuid}}"; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\.gltf\ShellEx\{{{#ThumbnailSlot}}"; ValueType: string; ValueName: ""; \
  ValueData: "{{{#MyThumbnailGuid}}"; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\.gltf\ShellEx\{{{#PreviewSlot}}"; ValueType: string; ValueName: ""; \
  ValueData: "{{{#MyPreviewGuid}}"; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\3DReview.gltf\ShellEx\{{{#ThumbnailSlot}}"; ValueType: string; ValueName: ""; \
  ValueData: "{{{#MyThumbnailGuid}}"; Tasks: shellext
Root: HKA; Subkey: "Software\Classes\3DReview.gltf\ShellEx\{{{#PreviewSlot}}"; ValueType: string; ValueName: ""; \
  ValueData: "{{{#MyPreviewGuid}}"; Tasks: shellext

[Run]
Filename: "{app}\{#MyAppExe}"; Description: "Launch {#MyAppName}"; \
  Flags: nowait postinstall skipifsilent

[Code]
// An all-users install from before 3D Review became per-user only. A per-user
// Setup can't see it (it looks under HKCU), so it would install a second copy
// beside it, and Windows would have two 3D Reviews registered. Stop instead, and
// say how to move to a per-user install.
function InitializeSetup(): Boolean;
var
  Key: string;
begin
  Key := 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{B6F4B0E9-2E1B-4C3A-9D2F-3D5E7A1C0F42}_is1';
  Result := not (RegKeyExists(HKLM64, Key) or RegKeyExists(HKLM32, Key));
  if not Result then
    SuppressibleMsgBox('3D Review is installed for all users on this computer. It now installs ' +
      'for one user at a time, and updates itself. Uninstall the all-users copy first ' +
      '(Settings > Apps, as an administrator), then run this Setup again.',
      mbError, MB_OK, IDOK);
end;

// The PATH entry behind the "addtopath" task, so `review3d-cli` runs from any
// terminal. Only the per-user PATH is touched. Launcher and other tools need none
// of it - they find review3d-cli.exe beside the viewer through the Uninstall key.
// The entry is removed on uninstall. (The same code as Bite's installer.)

const
  EnvironmentKey = 'Environment';

function PathDirs(const Path: string): TArrayOfString;
var
  Remaining, Item: string;
  Count, Position: Integer;
begin
  SetArrayLength(Result, 0);
  Remaining := Path;
  Count := 0;
  while Remaining <> '' do
  begin
    Position := Pos(';', Remaining);
    if Position = 0 then
    begin
      Item := Remaining;
      Remaining := '';
    end
    else
    begin
      Item := Copy(Remaining, 1, Position - 1);
      Remaining := Copy(Remaining, Position + 1, Length(Remaining) - Position);
    end;
    Item := Trim(Item);
    if Item <> '' then
    begin
      SetArrayLength(Result, Count + 1);
      Result[Count] := Item;
      Count := Count + 1;
    end;
  end;
end;

// True when Directory is already listed in Path. Compared case-insensitively and
// without any trailing slash, so a second install does not add a duplicate entry.
function PathContains(const Path, Directory: string): Boolean;
var
  Dirs: TArrayOfString;
  Wanted, Item: string;
  I: Integer;
begin
  Result := False;
  Wanted := Lowercase(RemoveBackslashUnlessRoot(Directory));
  Dirs := PathDirs(Path);
  for I := 0 to GetArrayLength(Dirs) - 1 do
  begin
    Item := Lowercase(RemoveBackslashUnlessRoot(Dirs[I]));
    if Item = Wanted then
    begin
      Result := True;
      Exit;
    end;
  end;
end;

procedure AddToUserPath(const Directory: string);
var
  Path: string;
begin
  if not RegQueryStringValue(HKCU, EnvironmentKey, 'Path', Path) then
    Path := '';
  if PathContains(Path, Directory) then
    Exit;
  if (Path <> '') and (Copy(Path, Length(Path), 1) <> ';') then
    Path := Path + ';';
  // REG_EXPAND_SZ: an existing PATH commonly holds %USERPROFILE% and friends, and
  // rewriting it as a plain string would freeze those at today's values.
  RegWriteExpandStringValue(HKCU, EnvironmentKey, 'Path', Path + Directory);
end;

procedure RemoveFromUserPath(const Directory: string);
var
  Path, Rebuilt, Wanted, Item: string;
  Dirs: TArrayOfString;
  I: Integer;
begin
  if not RegQueryStringValue(HKCU, EnvironmentKey, 'Path', Path) then
    Exit;
  Wanted := Lowercase(RemoveBackslashUnlessRoot(Directory));
  Dirs := PathDirs(Path);
  Rebuilt := '';
  for I := 0 to GetArrayLength(Dirs) - 1 do
  begin
    Item := Dirs[I];
    if Lowercase(RemoveBackslashUnlessRoot(Item)) <> Wanted then
    begin
      if Rebuilt <> '' then
        Rebuilt := Rebuilt + ';';
      Rebuilt := Rebuilt + Item;
    end;
  end;
  if Rebuilt = Path then
    Exit;
  if Rebuilt = '' then
    RegDeleteValue(HKCU, EnvironmentKey, 'Path')
  else
    RegWriteExpandStringValue(HKCU, EnvironmentKey, 'Path', Rebuilt);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  // ssPostInstall, so the install directory exists and the task selection is final.
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addtopath') then
    AddToUserPath(ExpandConstant('{app}'));
end;

// Remove a shell-extension slot only while it still names our class: another
// program may have registered its own handler there since.
procedure RemoveOwnSlot(const Owner, Slot, Clsid: string);
var
  Key, Current: string;
begin
  Key := 'Software\Classes\' + Owner + '\ShellEx\' + Slot;
  if RegQueryStringValue(HKA, Key, '', Current) and (CompareText(Current, Clsid) = 0) then
    RegDeleteKeyIncludingSubkeys(HKA, Key);
end;

procedure RemoveShellExtensionSlots;
var
  Owners: array[0..5] of string;
  I: Integer;
begin
  Owners[0] := '.fbx';
  Owners[1] := '3DReview.fbx';
  Owners[2] := '.glb';
  Owners[3] := '3DReview.glb';
  Owners[4] := '.gltf';
  Owners[5] := '3DReview.gltf';
  // Braces by concatenation: "{{" is the escape in the setup sections only, and
  // a Pascal string keeps both.
  for I := 0 to 5 do
  begin
    RemoveOwnSlot(Owners[I], '{' + '{#ThumbnailSlot}' + '}', '{' + '{#MyThumbnailGuid}' + '}');
    RemoveOwnSlot(Owners[I], '{' + '{#PreviewSlot}' + '}', '{' + '{#MyPreviewGuid}' + '}');
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    RemoveFromUserPath(ExpandConstant('{app}'));
    RemoveShellExtensionSlots;
  end;
end;
