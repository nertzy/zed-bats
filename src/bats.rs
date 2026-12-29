use std::collections::HashMap;
use std::path::PathBuf;
use std::{env, fs};

use zed_extension_api::serde_json::{Value, json};
use zed_extension_api::settings::{CommandSettings, LspSettings};
use zed_extension_api::{self as zed, LanguageServerId, LanguageServerInstallationStatus, Result};

const SERVER_ID: &str = "bats-bash-language-server";
const EXECUTABLE_NAME: &str = "bash-language-server";
const PACKAGE_NAME: &str = "bash-language-server";
const SERVER_PATH: &str = "node_modules/bash-language-server/out/cli.js";
const DEFAULT_LANGUAGE_DIALECT: &str = "bats";

struct BatsExtension {
    did_find_server: bool,
}

trait ServerHost {
    fn which(&self, binary_name: &str) -> Option<String>;
    fn shell_env(&self) -> zed::EnvVars;
    fn binary_settings(&self, server_id: &str) -> Option<CommandSettings>;
    fn server_exists(&self) -> bool;
    fn current_dir(&self) -> Result<PathBuf>;
    fn node_binary_path(&self) -> Result<String>;
    fn set_installation_status(&self, status: &LanguageServerInstallationStatus);
    fn npm_package_latest_version(&self, package_name: &str) -> Result<String>;
    fn npm_package_installed_version(&self, package_name: &str) -> Result<Option<String>>;
    fn npm_install_package(&self, package_name: &str, version: &str) -> Result<()>;
}

struct ZedHost<'a> {
    language_server_id: &'a LanguageServerId,
    worktree: &'a zed::Worktree,
}

impl ServerHost for ZedHost<'_> {
    fn which(&self, binary_name: &str) -> Option<String> {
        self.worktree.which(binary_name)
    }

    fn shell_env(&self) -> zed::EnvVars {
        self.worktree.shell_env()
    }

    fn binary_settings(&self, server_id: &str) -> Option<CommandSettings> {
        LspSettings::for_worktree(server_id, self.worktree)
            .ok()
            .and_then(|settings| settings.binary)
    }

    fn server_exists(&self) -> bool {
        fs::metadata(SERVER_PATH).is_ok_and(|stat| stat.is_file())
    }

    fn current_dir(&self) -> Result<PathBuf> {
        env::current_dir().map_err(|error| error.to_string())
    }

    fn node_binary_path(&self) -> Result<String> {
        zed::node_binary_path()
    }

    fn set_installation_status(&self, status: &LanguageServerInstallationStatus) {
        zed::set_language_server_installation_status(self.language_server_id, status);
    }

    fn npm_package_latest_version(&self, package_name: &str) -> Result<String> {
        zed::npm_package_latest_version(package_name)
    }

    fn npm_package_installed_version(&self, package_name: &str) -> Result<Option<String>> {
        zed::npm_package_installed_version(package_name)
    }

    fn npm_install_package(&self, package_name: &str, version: &str) -> Result<()> {
        zed::npm_install_package(package_name, version)
    }
}

fn ensure_server_id(language_server_id: &str) -> Result<()> {
    if language_server_id == SERVER_ID {
        Ok(())
    } else {
        Err(format!("unknown language server: {language_server_id}"))
    }
}

fn merge_env(mut base: zed::EnvVars, overrides: Option<HashMap<String, String>>) -> zed::EnvVars {
    if let Some(overrides) = overrides {
        let mut sorted: Vec<_> = overrides.into_iter().collect();
        sorted.sort_by(|(left, _), (right, _)| left.cmp(right));
        for (key, value) in sorted {
            if let Some((_, existing)) = base.iter_mut().find(|(k, _)| k == &key) {
                *existing = value;
            } else {
                base.push((key, value));
            }
        }
    }
    base
}

fn merge_defaults(target: &mut Value, defaults: Value) {
    if let (Value::Object(target_map), Value::Object(defaults_map)) = (target, defaults) {
        for (key, default_value) in defaults_map {
            match target_map.get_mut(&key) {
                Some(existing) => merge_defaults(existing, default_value),
                None => {
                    target_map.insert(key, default_value);
                }
            }
        }
    }
}

fn workspace_configuration(user_settings: Option<Value>) -> Value {
    let defaults = json!({
        "bashIde": {
            "shfmt": {
                "languageDialect": DEFAULT_LANGUAGE_DIALECT
            }
        }
    });

    match user_settings {
        None | Some(Value::Null) => defaults,
        Some(mut value) => {
            merge_defaults(&mut value, defaults);
            value
        }
    }
}

impl BatsExtension {
    fn resolve_command(
        &mut self,
        language_server_id: &str,
        host: &dyn ServerHost,
    ) -> Result<zed::Command> {
        ensure_server_id(language_server_id)?;

        let binary = host.binary_settings(SERVER_ID).unwrap_or(CommandSettings {
            path: None,
            arguments: None,
            env: None,
        });
        let env = merge_env(host.shell_env(), binary.env);
        let server_args = binary
            .arguments
            .unwrap_or_else(|| vec!["start".to_string()]);

        if let Some(path) = binary.path {
            return Ok(zed::Command {
                command: path,
                args: server_args,
                env,
            });
        }

        if let Some(path) = host.which(EXECUTABLE_NAME) {
            return Ok(zed::Command {
                command: path,
                args: server_args,
                env,
            });
        }

        self.ensure_npm_server(host)?;
        let script_path = host
            .current_dir()?
            .join(SERVER_PATH)
            .to_string_lossy()
            .into_owned();
        let mut args = Vec::with_capacity(1 + server_args.len());
        args.push(script_path);
        args.extend(server_args);

        Ok(zed::Command {
            command: host.node_binary_path()?,
            args,
            env,
        })
    }

    fn ensure_npm_server(&mut self, host: &dyn ServerHost) -> Result<()> {
        let server_exists = host.server_exists();
        if self.did_find_server && server_exists {
            return Ok(());
        }

        host.set_installation_status(&LanguageServerInstallationStatus::CheckingForUpdate);
        let version = match host.npm_package_latest_version(PACKAGE_NAME) {
            Ok(version) => version,
            Err(error) => {
                if server_exists {
                    self.did_find_server = true;
                    return Ok(());
                }
                return Err(error);
            }
        };

        if !server_exists
            || host.npm_package_installed_version(PACKAGE_NAME)?.as_ref() != Some(&version)
        {
            host.set_installation_status(&LanguageServerInstallationStatus::Downloading);
            match host.npm_install_package(PACKAGE_NAME, &version) {
                Ok(()) => {
                    if !host.server_exists() {
                        return Err(format!(
                            "installed package '{PACKAGE_NAME}' did not contain expected path '{SERVER_PATH}'",
                        ));
                    }
                }
                Err(error) => {
                    if !host.server_exists() {
                        return Err(error);
                    }
                }
            }
        }

        self.did_find_server = true;
        Ok(())
    }
}

impl zed::Extension for BatsExtension {
    fn new() -> Self {
        Self {
            did_find_server: false,
        }
    }

    fn language_server_command(
        &mut self,
        language_server_id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        let host = ZedHost {
            language_server_id,
            worktree,
        };
        self.resolve_command(language_server_id.as_ref(), &host)
    }

    fn language_server_initialization_options(
        &mut self,
        language_server_id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<Option<Value>> {
        ensure_server_id(language_server_id.as_ref())?;
        Ok(LspSettings::for_worktree(SERVER_ID, worktree)
            .ok()
            .and_then(|settings| settings.initialization_options))
    }

    fn language_server_workspace_configuration(
        &mut self,
        language_server_id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<Option<Value>> {
        ensure_server_id(language_server_id.as_ref())?;
        let user_settings = LspSettings::for_worktree(SERVER_ID, worktree)
            .ok()
            .and_then(|settings| settings.settings);
        Ok(Some(workspace_configuration(user_settings)))
    }
}

zed::register_extension!(BatsExtension);

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    struct FakeHost {
        which_result: Option<String>,
        shell_env: zed::EnvVars,
        binary_settings: Option<CommandSettings>,
        server_exists: Cell<bool>,
        current_dir: PathBuf,
        node_binary_path: Result<String>,
        latest_version: Result<String>,
        installed_version: Result<Option<String>>,
        install_result: RefCell<Option<Result<()>>>,
        install_creates_server: bool,
        statuses: RefCell<Vec<String>>,
        installed_calls: RefCell<Vec<(String, String)>>,
        latest_version_calls: Cell<usize>,
    }

    impl FakeHost {
        fn new() -> Self {
            Self {
                which_result: None,
                shell_env: vec![("PATH".into(), "/usr/local/bin:/usr/bin".into())],
                binary_settings: None,
                server_exists: Cell::new(false),
                current_dir: PathBuf::from("/ext/bats"),
                node_binary_path: Ok("/zed/node".into()),
                latest_version: Ok("5.8.1".into()),
                installed_version: Ok(None),
                install_result: RefCell::new(Some(Ok(()))),
                install_creates_server: true,
                statuses: RefCell::new(Vec::new()),
                installed_calls: RefCell::new(Vec::new()),
                latest_version_calls: Cell::new(0),
            }
        }
    }

    impl ServerHost for FakeHost {
        fn which(&self, binary_name: &str) -> Option<String> {
            assert_eq!(binary_name, EXECUTABLE_NAME);
            self.which_result.clone()
        }

        fn shell_env(&self) -> zed::EnvVars {
            self.shell_env.clone()
        }

        fn binary_settings(&self, server_id: &str) -> Option<CommandSettings> {
            assert_eq!(server_id, SERVER_ID);
            self.binary_settings
                .as_ref()
                .map(|settings| CommandSettings {
                    path: settings.path.clone(),
                    arguments: settings.arguments.clone(),
                    env: settings.env.clone(),
                })
        }

        fn server_exists(&self) -> bool {
            self.server_exists.get()
        }

        fn current_dir(&self) -> Result<PathBuf> {
            Ok(self.current_dir.clone())
        }

        fn node_binary_path(&self) -> Result<String> {
            self.node_binary_path.clone()
        }

        fn set_installation_status(&self, status: &LanguageServerInstallationStatus) {
            let label = match status {
                LanguageServerInstallationStatus::None => "none",
                LanguageServerInstallationStatus::CheckingForUpdate => "checking",
                LanguageServerInstallationStatus::Downloading => "downloading",
                LanguageServerInstallationStatus::Failed(_) => "failed",
            };
            self.statuses.borrow_mut().push(label.into());
        }

        fn npm_package_latest_version(&self, package_name: &str) -> Result<String> {
            assert_eq!(package_name, PACKAGE_NAME);
            self.latest_version_calls
                .set(self.latest_version_calls.get() + 1);
            self.latest_version.clone()
        }

        fn npm_package_installed_version(&self, package_name: &str) -> Result<Option<String>> {
            assert_eq!(package_name, PACKAGE_NAME);
            self.installed_version.clone()
        }

        fn npm_install_package(&self, package_name: &str, version: &str) -> Result<()> {
            self.installed_calls
                .borrow_mut()
                .push((package_name.into(), version.into()));
            let result = self.install_result.borrow_mut().take().unwrap_or(Ok(()));
            if result.is_ok() && self.install_creates_server {
                self.server_exists.set(true);
            }
            result
        }
    }

    #[test]
    fn workspace_configuration_defaults_shfmt_language_dialect_to_bats() {
        assert_eq!(
            workspace_configuration(None),
            json!({
                "bashIde": {
                    "shfmt": {
                        "languageDialect": "bats"
                    }
                }
            })
        );
        assert_eq!(
            workspace_configuration(Some(Value::Null)),
            json!({
                "bashIde": {
                    "shfmt": {
                        "languageDialect": "bats"
                    }
                }
            })
        );
    }

    #[test]
    fn workspace_configuration_merges_user_settings_over_defaults() {
        let user = json!({
            "bashIde": {
                "shellcheckPath": "/opt/homebrew/bin/shellcheck",
                "shfmt": {
                    "caseIndent": true
                }
            },
            "extra": "kept"
        });

        assert_eq!(
            workspace_configuration(Some(user)),
            json!({
                "bashIde": {
                    "shellcheckPath": "/opt/homebrew/bin/shellcheck",
                    "shfmt": {
                        "caseIndent": true,
                        "languageDialect": "bats"
                    }
                },
                "extra": "kept"
            })
        );
    }

    #[test]
    fn workspace_configuration_respects_user_language_dialect_override() {
        let user = json!({
            "bashIde": {
                "shfmt": {
                    "languageDialect": "bash"
                }
            }
        });

        assert_eq!(
            workspace_configuration(Some(user)),
            json!({
                "bashIde": {
                    "shfmt": {
                        "languageDialect": "bash"
                    }
                }
            })
        );
    }

    #[test]
    fn workspace_configuration_preserves_explicit_non_object_values() {
        let user = json!({
            "bashIde": {
                "shfmt": false
            }
        });

        assert_eq!(
            workspace_configuration(Some(user)),
            json!({
                "bashIde": {
                    "shfmt": false
                }
            })
        );
    }

    #[test]
    fn resolve_command_rejects_unknown_server_id() {
        let mut ext = BatsExtension {
            did_find_server: false,
        };
        let host = FakeHost::new();

        let error = ext.resolve_command("other-server", &host).unwrap_err();
        assert_eq!(error, "unknown language server: other-server");
    }

    #[test]
    fn resolve_command_uses_explicit_binary_settings_first() {
        let mut ext = BatsExtension {
            did_find_server: false,
        };
        let mut host = FakeHost::new();
        host.which_result = Some("/usr/local/bin/bash-language-server".into());
        host.binary_settings = Some(CommandSettings {
            path: Some("/custom/bash-language-server".into()),
            arguments: Some(vec!["start".into(), "--debug".into()]),
            env: Some(HashMap::from([
                ("PATH".into(), "/custom/bin".into()),
                ("BASH_IDE_LOG_LEVEL".into(), "debug".into()),
            ])),
        });

        let command = ext.resolve_command(SERVER_ID, &host).unwrap();
        assert_eq!(command.command, "/custom/bash-language-server");
        assert_eq!(command.args, vec!["start", "--debug"]);
        assert_eq!(
            command.env,
            vec![
                ("PATH".into(), "/custom/bin".into()),
                ("BASH_IDE_LOG_LEVEL".into(), "debug".into()),
            ]
        );
        assert_eq!(host.latest_version_calls.get(), 0);
    }

    #[test]
    fn resolve_command_prefers_path_binary_without_touching_npm() {
        let mut ext = BatsExtension {
            did_find_server: false,
        };
        let mut host = FakeHost::new();
        host.which_result = Some("/opt/homebrew/bin/bash-language-server".into());

        let command = ext.resolve_command(SERVER_ID, &host).unwrap();
        assert_eq!(command.command, "/opt/homebrew/bin/bash-language-server");
        assert_eq!(command.args, vec!["start"]);
        assert_eq!(command.env, host.shell_env);
        assert_eq!(host.latest_version_calls.get(), 0);
        assert!(host.installed_calls.borrow().is_empty());
        assert!(host.statuses.borrow().is_empty());
    }

    #[test]
    fn resolve_command_installs_npm_package_when_missing_from_path() {
        let mut ext = BatsExtension {
            did_find_server: false,
        };
        let host = FakeHost::new();

        let command = ext.resolve_command(SERVER_ID, &host).unwrap();
        assert_eq!(command.command, "/zed/node");
        assert_eq!(
            command.args,
            vec![
                "/ext/bats/node_modules/bash-language-server/out/cli.js",
                "start",
            ]
        );
        assert_eq!(command.env, host.shell_env);
        assert_eq!(*host.statuses.borrow(), vec!["checking", "downloading"]);
        assert_eq!(
            *host.installed_calls.borrow(),
            vec![("bash-language-server".into(), "5.8.1".into())]
        );

        // Subsequent calls reuse the verified server without hitting npm again.
        let second = ext.resolve_command(SERVER_ID, &host).unwrap();
        assert_eq!(second.command, "/zed/node");
        assert_eq!(host.latest_version_calls.get(), 1);
    }

    #[test]
    fn resolve_command_skips_download_when_latest_version_is_already_installed() {
        let mut ext = BatsExtension {
            did_find_server: false,
        };
        let mut host = FakeHost::new();
        host.server_exists.set(true);
        host.installed_version = Ok(Some("5.8.1".into()));

        let command = ext.resolve_command(SERVER_ID, &host).unwrap();
        assert_eq!(command.command, "/zed/node");
        assert_eq!(*host.statuses.borrow(), vec!["checking"]);
        assert!(host.installed_calls.borrow().is_empty());
    }

    #[test]
    fn resolve_command_falls_back_to_existing_install_when_offline() {
        let mut ext = BatsExtension {
            did_find_server: false,
        };
        let mut host = FakeHost::new();
        host.server_exists.set(true);
        host.latest_version = Err("network unreachable".into());

        let command = ext.resolve_command(SERVER_ID, &host).unwrap();
        assert_eq!(command.command, "/zed/node");
        assert!(host.installed_calls.borrow().is_empty());
    }

    #[test]
    fn resolve_command_falls_back_to_existing_install_when_upgrade_fails() {
        let mut ext = BatsExtension {
            did_find_server: false,
        };
        let mut host = FakeHost::new();
        host.server_exists.set(true);
        host.installed_version = Ok(Some("5.7.0".into()));
        host.install_result = RefCell::new(Some(Err("npm install failed".into())));

        let command = ext.resolve_command(SERVER_ID, &host).unwrap();
        assert_eq!(command.command, "/zed/node");
    }

    #[test]
    fn resolve_command_errors_when_install_fails_without_existing_binary() {
        let mut ext = BatsExtension {
            did_find_server: false,
        };
        let mut host = FakeHost::new();
        host.install_result = RefCell::new(Some(Err("npm install failed".into())));

        let error = ext.resolve_command(SERVER_ID, &host).unwrap_err();
        assert_eq!(error, "npm install failed");
    }

    #[test]
    fn resolve_command_errors_when_offline_without_existing_binary() {
        let mut ext = BatsExtension {
            did_find_server: false,
        };
        let mut host = FakeHost::new();
        host.latest_version = Err("network unreachable".into());

        let error = ext.resolve_command(SERVER_ID, &host).unwrap_err();
        assert_eq!(error, "network unreachable");
    }

    #[test]
    fn resolve_command_errors_when_installed_package_lacks_expected_cli() {
        let mut ext = BatsExtension {
            did_find_server: false,
        };
        let mut host = FakeHost::new();
        host.install_creates_server = false;

        let error = ext.resolve_command(SERVER_ID, &host).unwrap_err();
        assert_eq!(
            error,
            format!(
                "installed package '{PACKAGE_NAME}' did not contain expected path '{SERVER_PATH}'"
            )
        );
    }

    #[test]
    fn resolve_command_forwards_binary_arguments_to_npm_installed_server() {
        let mut ext = BatsExtension {
            did_find_server: false,
        };
        let mut host = FakeHost::new();
        host.binary_settings = Some(CommandSettings {
            path: None,
            arguments: Some(vec!["start".into(), "--debug".into()]),
            env: None,
        });

        let command = ext.resolve_command(SERVER_ID, &host).unwrap();
        assert_eq!(command.command, "/zed/node");
        assert_eq!(
            command.args,
            vec![
                "/ext/bats/node_modules/bash-language-server/out/cli.js",
                "start",
                "--debug",
            ]
        );
    }

    #[test]
    fn resolve_command_reinstalls_when_cached_server_disappears() {
        let mut ext = BatsExtension {
            did_find_server: false,
        };
        let host = FakeHost::new();

        ext.resolve_command(SERVER_ID, &host).unwrap();
        assert_eq!(
            *host.installed_calls.borrow(),
            vec![("bash-language-server".into(), "5.8.1".into())]
        );

        host.server_exists.set(false);
        ext.resolve_command(SERVER_ID, &host).unwrap();
        assert_eq!(
            *host.installed_calls.borrow(),
            vec![
                ("bash-language-server".into(), "5.8.1".into()),
                ("bash-language-server".into(), "5.8.1".into()),
            ]
        );
    }
}
