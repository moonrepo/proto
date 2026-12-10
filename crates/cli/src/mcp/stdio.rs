//! While the MCP server runs, stdin and stdout carry its JSON-RPC channel, but
//! they're also what every child process inherits, and what any code writes to
//! with `print!`. A plugin that streams a command's output (like rust with
//! `rustup`), a post-install script, or a build step would then write to the
//! channel, or read the client's messages from it.
//!
//! So before serving, move the channel to descriptors of its own, which child
//! processes don't inherit, and point stdout at stderr, and stdin at the null
//! device, for the rest of the process. Anything else still written to stdout
//! then shows up in the server's log instead of corrupting the channel.

use std::io::{self, Write};

/// Take the JSON-RPC channel off the standard streams, and return its reader
/// and writer. Must be called once, before anything reads from stdin.
pub fn take_stdio() -> io::Result<(tokio::fs::File, tokio::fs::File)> {
    // Anything buffered so far was meant for stdout
    io::stdout().flush()?;

    let (reader, writer) = imp::take_stdio()?;

    Ok((
        tokio::fs::File::from_std(reader),
        tokio::fs::File::from_std(writer),
    ))
}

#[cfg(unix)]
mod imp {
    use std::fs::File;
    use std::io;
    use std::os::fd::{AsFd, AsRawFd, RawFd};

    pub fn take_stdio() -> io::Result<(File, File)> {
        // Duplicated with close-on-exec, so child processes don't inherit them
        let reader = File::from(io::stdin().as_fd().try_clone_to_owned()?);
        let writer = File::from(io::stdout().as_fd().try_clone_to_owned()?);

        // Duplicating over a descriptor keeps its number, which is what child
        // processes inherit, so `null` can be closed afterwards
        let null = File::open("/dev/null")?;

        redirect(null.as_raw_fd(), libc::STDIN_FILENO)?;
        redirect(libc::STDERR_FILENO, libc::STDOUT_FILENO)?;

        Ok((reader, writer))
    }

    fn redirect(from: RawFd, to: RawFd) -> io::Result<()> {
        // SAFETY: Both are open descriptors, and `dup2` closes `to` first
        if unsafe { libc::dup2(from, to) } == -1 {
            return Err(io::Error::last_os_error());
        }

        Ok(())
    }
}

#[cfg(windows)]
mod imp {
    use std::fs::File;
    use std::io;
    use std::os::windows::io::{AsHandle, AsRawHandle, IntoRawHandle, RawHandle};
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    use windows_sys::Win32::System::Console::{
        STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
    };

    pub fn take_stdio() -> io::Result<(File, File)> {
        let stdin = io::stdin().as_raw_handle();
        let stdout = io::stdout().as_raw_handle();

        // Duplicated as handles that child processes don't inherit
        let reader = File::from(io::stdin().as_handle().try_clone_to_owned()?);
        let writer = File::from(io::stdout().as_handle().try_clone_to_owned()?);

        // Child processes inherit the standard handles that are set when they
        // spawn, so the null device must stay open for the rest of the process
        let null = File::open("NUL")?.into_raw_handle();

        redirect(STD_INPUT_HANDLE, null)?;
        redirect(STD_OUTPUT_HANDLE, io::stderr().as_raw_handle())?;

        // Child processes also inherit every handle marked as inheritable,
        // which the originals usually are, as the client created them for us.
        // Ignore failures, as some console handles (without a client) reject it
        for handle in [stdin, stdout] {
            // SAFETY: The handles are still open, as nothing closed them
            unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
        }

        Ok((reader, writer))
    }

    fn redirect(kind: STD_HANDLE, handle: RawHandle) -> io::Result<()> {
        // SAFETY: The handle is open, and stays open for the rest of the process
        if unsafe { SetStdHandle(kind, handle) } == 0 {
            return Err(io::Error::last_os_error());
        }

        Ok(())
    }
}
