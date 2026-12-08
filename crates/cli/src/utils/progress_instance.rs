use proto_core::reporter::ProtoConsole;
use starbase_console::ConsoleError;
use starbase_console::ui::{ProgressReporter, ProgressState};
use std::ops::Deref;
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinHandle;

pub struct ProgressInstance {
    pub handle: JoinHandle<Result<(), ConsoleError>>,
    pub reporter: ProgressReporter,
}

impl ProgressInstance {
    pub async fn stop(self) -> Result<(), ConsoleError> {
        self.reporter.exit();

        if let Ok(result) = self.handle.await {
            result?;
        }

        Ok(())
    }
}

impl Deref for ProgressInstance {
    type Target = ProgressReporter;

    fn deref(&self) -> &Self::Target {
        &self.reporter
    }
}

pub fn monitor_non_tty_progress(
    console: ProtoConsole,
    reporter: ProgressReporter,
    id: Option<String>,
) -> JoinHandle<Result<(), ConsoleError>> {
    let receiver = reporter.subscribe();

    tokio::spawn(Box::pin(async move {
        forward_messages(receiver, |message| {
            if !console.out.is_quiet() {
                let _ = console.progress(message, id.clone());
            }
        })
        .await;

        Ok(())
    }))
}

async fn forward_messages(
    mut receiver: Receiver<ProgressState>,
    mut on_message: impl FnMut(String),
) {
    loop {
        match receiver.recv().await {
            Ok(ProgressState::Exit) | Err(RecvError::Closed) => {
                break;
            }
            Ok(ProgressState::Message(message)) => {
                on_message(message);
            }
            // The channel drops the oldest states when this falls behind, like
            // during a download that reports progress for every chunk, so keep
            // receiving, otherwise all later messages are lost
            Ok(_) | Err(RecvError::Lagged(_)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn forwards_messages_after_falling_behind() {
        let reporter = ProgressReporter::default();
        let receiver = reporter.subscribe();

        reporter.set_message("Downloading");

        // More states than the channel holds, so the receiver lags
        for value in 0..5000 {
            reporter.set_value(value);
        }

        reporter.set_message("Installed");
        reporter.exit();

        let mut messages = vec![];

        forward_messages(receiver, |message| messages.push(message)).await;

        assert_eq!(messages, ["Installed"]);
    }
}
