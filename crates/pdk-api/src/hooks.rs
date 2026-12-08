use crate::api::PluginContext;
use warpgate_api::*;

/// Enumeration of all available hook functions that can be implemented by plugins.
///
/// Hook functions are called at specific points during proto operations to allow
/// plugins to customize behavior, perform setup/cleanup, or modify the environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HookFunction {
    /// Pre-install hook.
    ///
    /// Called before a tool installation begins, allowing plugins to perform setup
    /// tasks, validate prerequisites, or modify the installation environment.
    ///
    /// **Input:** [`InstallHook`] | **Output:** None
    PreInstall,

    /// Post-install hook.
    ///
    /// Called after a tool installation completes successfully, allowing plugins
    /// to perform cleanup tasks, configure the tool, or set up additional resources.
    ///
    /// **Input:** [`InstallHook`] | **Output:** None
    PostInstall,
}

impl HookFunction {
    /// Get the string representation of the hook function name.
    ///
    /// This returns the actual function name that should be used when calling
    /// the hook function via WASM.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PreInstall => "pre_install",
            Self::PostInstall => "post_install",
        }
    }
}

impl AsRef<str> for HookFunction {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

api_struct!(
    /// Input passed to the `pre_install` and `post_install` hooks,
    /// while a `proto install` command is running.
    pub struct InstallHook {
        /// Current tool context.
        pub context: PluginContext,

        /// Whether the install was forced or not.
        pub forced: bool,

        /// Arguments passed after `--` that was directly passed to the tool's executable.
        pub passthrough_args: Vec<String>,

        /// Whether the resolved version was pinned.
        pub pinned: bool,

        /// Hide install output.
        pub quiet: bool,
    }
);
