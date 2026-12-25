//! The `review3d-cli` command for what is on screen, put on the clipboard: run
//! this stack on this model, or check it against this profile.
//!
//! The tool reads a stack or a profile from a file, so one no file holds is saved
//! first, and the command is copied once it has been.

use std::path::Path;

use crate::{App, keys};

/// The folder a copied command writes to, beside the model: never the model's own
/// folder, where the result would have the model's name.
const RESULTS_FOLDER: &str = "optimized";

impl App {
    /// Copy the command that runs the Opt stack on the model on screen.
    pub(crate) fn copy_optimize_command(&mut self) {
        match on_disk(self.ui.opt.preset_file()) {
            Some(preset) => self.copy_optimize_command_with(&absolute(preset)),
            None => self.save_opt_preset(true),
        }
    }

    /// Copy that command with the stack `preset` holds.
    pub(crate) fn copy_optimize_command_with(&mut self, preset: &str) {
        if let Some(model) = self.scene.files.first() {
            let command = optimize_command(Shell::HERE, model, preset);
            self.copy_command(command);
        }
    }

    /// Copy the command that checks the model on screen against the audit profile.
    /// A built-in one has a name the tool knows, and needs no file.
    pub(crate) fn copy_check_command(&mut self) {
        let profile = &self.ui.aud.profile;
        if profile.is_builtin() {
            self.copy_check_command_with(profile.base.as_str());
            return;
        }
        match on_disk(self.ui.aud.profile_file()) {
            Some(file) => self.copy_check_command_with(&absolute(file)),
            None => self.save_audit_profile(true),
        }
    }

    /// Copy that command with `profile`, a built-in one's name or a file.
    pub(crate) fn copy_check_command_with(&mut self, profile: &str) {
        if let Some(model) = self.scene.files.first() {
            let command = check_command(Shell::HERE, model, profile);
            self.copy_command(command);
        }
    }

    fn copy_command(&mut self, command: String) {
        let Some(ctx) = self.egui_ctx.as_ref() else {
            return;
        };
        // Queued now, put on the clipboard by the next frame's platform output,
        // which the redraw below makes happen.
        ctx.copy_text(command);
        self.notifications
            .success(review_localization::tr(keys::app_notifications::COMMAND_COPIED).into_owned());
        self.explain_cli_install();
        self.redraw.requested = true;
    }
}

/// `file`, unless it has been moved or deleted since it was saved or loaded.
fn on_disk(file: Option<&Path>) -> Option<&Path> {
    file.filter(|path| path.is_file())
}

fn optimize_command(shell: Shell, model: &Path, preset: &str) -> String {
    let out = absolute(&model.with_file_name(RESULTS_FOLDER));
    let [model, preset, out] = [&absolute(model), preset, &out].map(|text| shell.quote(text));
    // localization: exempt a command line
    format!("review3d-cli optimize {model} --preset {preset} --out {out}")
}

fn check_command(shell: Shell, model: &Path, profile: &str) -> String {
    let [model, profile] = [&absolute(model), profile].map(|text| shell.quote(text));
    // localization: exempt a command line
    format!("review3d-cli check {model} --profile {profile}")
}

/// `path` from the root, since a terminal opens in a folder of its own choosing.
/// The viewer is given a relative one when it is started from a command line.
pub(crate) fn absolute(path: &Path) -> String {
    std::path::absolute(path)
        .unwrap_or_else(|_| path.to_owned())
        .to_string_lossy()
        .into_owned()
}

/// Whose quoting a command is written in.
#[derive(Debug, Clone, Copy)]
enum Shell {
    /// Any shell of macOS and Linux.
    Posix,
    /// PowerShell and the Command Prompt.
    Windows,
}

impl Shell {
    const HERE: Self = if cfg!(windows) {
        Self::Windows
    } else {
        Self::Posix
    };

    /// `text` as one argument, left as it is where every character is plain.
    fn quote(self, text: &str) -> String {
        let plain = |c: char| {
            c.is_ascii_alphanumeric()
                || matches!(c, '/' | '.' | '_' | '-')
                || (matches!(self, Shell::Windows) && matches!(c, '\\' | ':'))
        };
        if !text.is_empty() && text.chars().all(plain) {
            return text.to_owned();
        }
        match self {
            Shell::Posix => format!("'{}'", text.replace('\'', r"'\''")),
            // Both of Windows' shells read double quotes, and a file name cannot
            // hold one. PowerShell looks inside them, though: for a variable, a
            // backtick, or one of the curly quotes, each of which it takes for
            // the end. A name with one of those is quoted for PowerShell alone,
            // which is what a terminal on Windows opens.
            Shell::Windows if !text.contains(['$', '`', '\u{201c}', '\u{201d}', '\u{201e}']) => {
                format!("\"{text}\"")
            }
            Shell::Windows => {
                let mut quoted = String::from("'");
                for c in text.chars() {
                    quoted.push(c);
                    if matches!(c, '\'' | '\u{2018}'..='\u{201b}') {
                        quoted.push(c);
                    }
                }
                quoted.push('\'');
                quoted
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use review_audit::{AuditProfile, Engine};
    use review_optimize::OpKind;

    use super::*;
    use crate::dialog::DialogAnswer;
    use crate::scene::Scene;
    use crate::test_scene::TestScene;

    /// A viewer with `model` open, and a clipboard the test can read.
    fn viewer_with(model: PathBuf) -> App {
        App {
            egui_ctx: Some(egui::Context::default()),
            scene: Scene {
                files: vec![model],
                ..Scene::default()
            },
            ..App::default()
        }
    }

    /// The command waiting to go on the clipboard, taken off it.
    fn copied(app: &App) -> Option<String> {
        let ctx = app.egui_ctx.as_ref().expect("made with one");
        let commands = ctx.output_mut(|output| std::mem::take(&mut output.commands));
        commands.into_iter().find_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text),
            _ => None,
        })
    }

    /// Answer the save dialog a copy opened, with the stack as it was then.
    fn save_as(app: &mut App, path: &Path) {
        let stack = Arc::clone(&app.ui.opt.stack);
        app.handle_dialog_done(Some(Box::new(DialogAnswer::SavePreset {
            path: path.to_owned(),
            json: review_optimize::preset::to_json(&stack).expect("a stack is written"),
            stack,
            copy_command: true,
        })));
    }

    /// The command names a file, so it is only given once a file holds the list on
    /// screen: not the list as it was before the last edit.
    #[test]
    fn a_stack_is_saved_before_its_command_is_copied() {
        let scene = TestScene::new("command_stack");
        let model = scene.model();
        let preset = scene.file("Studio props.json");
        let expected = optimize_command(Shell::HERE, &model, &absolute(&preset));
        let mut app = viewer_with(model);
        app.ui.opt.edit_stack(|stack| {
            stack.push_op(OpKind::VertexFetch);
        });

        app.copy_optimize_command();
        assert_eq!(copied(&app), None, "no file holds it yet");
        save_as(&mut app, &preset);
        assert_eq!(copied(&app).as_ref(), Some(&expected));
        app.copy_optimize_command();
        assert_eq!(copied(&app).as_ref(), Some(&expected), "asked for again");

        let before = Arc::clone(&app.ui.opt.stack);
        app.ui.opt.edit_stack(|stack| stack.ops[0].enabled = false);
        app.copy_optimize_command();
        assert_eq!(copied(&app), None, "the file is behind");
        app.ui.opt.set_stack(before);
        app.copy_optimize_command();
        assert_eq!(copied(&app).as_ref(), Some(&expected), "the edit is undone");

        std::fs::remove_file(&preset).expect("it was saved");
        app.copy_optimize_command();
        assert_eq!(copied(&app), None, "the file is gone");
    }

    /// A stack loaded from a file is in that file.
    #[test]
    fn a_loaded_preset_is_named_in_the_command() {
        let scene = TestScene::new("command_loaded");
        let preset = scene.file("props.json");
        let mut app = viewer_with(scene.model());
        app.ui.opt.edit_stack(|stack| {
            stack.push_op(OpKind::VertexFetch);
        });
        save_as(&mut app, &preset);
        let mut next = viewer_with(scene.model());
        next.read_opt_preset(&preset);
        next.copy_optimize_command();
        assert_eq!(copied(&next), copied(&app));
    }

    /// The tool knows the built-in profiles by name. Any other is a file, named
    /// after the profile was saved to it or loaded from it.
    #[test]
    fn a_profile_is_named_or_saved_first() {
        let scene = TestScene::new("command_profile");
        let model = scene.model();
        let mut app = viewer_with(model.clone());
        app.ui
            .aud
            .set_profile(AuditProfile::builtin(Engine::Unreal).into());
        app.copy_check_command();
        let builtin = check_command(Shell::HERE, &model, "unreal");
        assert_eq!(copied(&app), Some(builtin));

        app.ui.aud.edit_profile(|profile| {
            let rule = profile.rules.values_mut().next().expect("it has rules");
            rule.enabled = !rule.enabled;
        });
        app.copy_check_command();
        assert_eq!(copied(&app), None, "no file holds the change");

        let file = scene.file("Studio.json");
        let expected = check_command(Shell::HERE, &model, &absolute(&file));
        app.handle_dialog_done(Some(Box::new(DialogAnswer::SaveAuditProfile {
            path: file.clone(),
            profile: Arc::clone(&app.ui.aud.profile),
            copy_command: true,
        })));
        assert_eq!(copied(&app).as_ref(), Some(&expected));
        app.copy_check_command();
        assert_eq!(copied(&app).as_ref(), Some(&expected), "asked for again");

        let mut next = viewer_with(model);
        next.read_audit_profile(&file);
        next.copy_check_command();
        assert_eq!(copied(&next).as_ref(), Some(&expected), "loaded");
    }

    /// The results go beside the model, not over it.
    #[test]
    #[cfg(unix)]
    fn a_command_is_whole() {
        let model = Path::new("/art/big rock/rock.fbx");
        assert_eq!(
            optimize_command(Shell::Posix, model, "/art/lods.json"),
            "review3d-cli optimize '/art/big rock/rock.fbx' --preset /art/lods.json \
             --out '/art/big rock/optimized'"
        );
        assert_eq!(
            check_command(Shell::Posix, model, "unity"),
            "review3d-cli check '/art/big rock/rock.fbx' --profile unity"
        );
    }

    /// A shell hands the program the very name that was quoted, whatever is in it.
    #[test]
    #[cfg(unix)]
    fn a_shell_reads_back_what_was_quoted() {
        for name in [
            "/art/rock.fbx",
            "/art/big rock.fbx",
            "/art/Ann's rock.fbx",
            "/art/$HOME `rock` \"1\" !2 *.fbx",
            "/art/~rock; echo & (x) \\ #.fbx",
            "/art/F\u{fc}\u{df}e \u{201c}x\u{201d}.fbx",
            "",
        ] {
            let quoted = Shell::Posix.quote(name);
            let read = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(format!("printf %s {quoted}"))
                .output()
                .expect("every Unix has a shell");
            assert_eq!(String::from_utf8_lossy(&read.stdout), name, "{quoted}");
        }
    }

    /// Double quotes for both of Windows' shells, and PowerShell's own for a name
    /// PowerShell would read into.
    #[test]
    fn windows_paths_are_quoted_for_its_shells() {
        for (path, quoted) in [
            (r"C:\art\rock.fbx", r"C:\art\rock.fbx"),
            (r"C:\big art\rock.fbx", r#""C:\big art\rock.fbx""#),
            (r"C:\R&D (new)\Ann's.fbx", r#""C:\R&D (new)\Ann's.fbx""#),
            (r"C:\art\$rock.fbx", r"'C:\art\$rock.fbx'"),
            (r"C:\art\`a' $b.fbx", r"'C:\art\`a'' $b.fbx'"),
            (
                "C:\\art\\\u{201c}a\u{201d} \u{2019}b.fbx",
                "'C:\\art\\\u{201c}a\u{201d} \u{2019}\u{2019}b.fbx'",
            ),
        ] {
            assert_eq!(Shell::Windows.quote(path), quoted);
        }
    }
}
