use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempPath;
use uuid::Uuid;

const PREVIOUS: &str = "MANGOSNIP_UPDATE_PREVIOUS";
const WRITE_ERROR: &str =
    "Can't update this copy. Move MangoSnip to a writable folder and try again.";

pub(crate) struct Staged {
    target: PathBuf,
    file: TempPath,
    digest: [u8; 32],
}

pub(super) fn stage(bytes: &[u8]) -> Result<Staged, String> {
    env::current_exe()
        .and_then(|path| path.canonicalize())
        .and_then(|target| Staged::write(target, bytes))
        .map_err(|_| WRITE_ERROR.to_owned())
}

fn backup(target: &Path, id: Uuid) -> PathBuf {
    target.with_file_name(format!(".mangosnip-{id}.previous"))
}

impl Staged {
    fn write(target: PathBuf, bytes: &[u8]) -> io::Result<Self> {
        let parent = target
            .parent()
            .ok_or_else(|| io::Error::other(WRITE_ERROR))?;
        let mut file = tempfile::Builder::new()
            .prefix(".mangosnip-")
            .tempfile_in(parent)?;
        file.write_all(bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&target)?.permissions().mode() & 0o777;
            file.as_file()
                .set_permissions(fs::Permissions::from_mode(mode))?;
        }
        file.as_file().sync_all()?;
        Ok(Self {
            target,
            file: file.into_temp_path(),
            digest: Sha256::digest(bytes).into(),
        })
    }

    // Only the explicit Install and restart command can send a staged file
    // out of the UI. Keep the instance lock through the swap.
    pub(crate) fn restart(self, instance: crate::shell::Instance) -> io::Result<()> {
        self.replace(move |target, id| {
            drop(instance);
            Command::new(target).env(PREVIOUS, id.to_string()).spawn()?;
            Ok(())
        })
    }

    fn replace(self, launch: impl FnOnce(&Path, Uuid) -> io::Result<()>) -> io::Result<()> {
        let Self {
            target,
            file,
            digest,
        } = self;
        let mut hash = Sha256::new();
        io::copy(
            &mut fs::File::open(&file)?.take(super::github::MAX_ASSET as u64 + 1),
            &mut hash,
        )?;
        if <[u8; 32]>::from(hash.finalize()) != digest {
            return Err(io::Error::other(
                "The staged update changed. Reopen MangoSnip and try again.",
            ));
        }

        let id = Uuid::new_v4();
        let old = backup(&target, id);
        // Windows locks running executables for deletion, but allows a
        // rename. On Unix retain a rollback link and atomically replace.
        #[cfg(windows)]
        {
            fs::rename(&target, &old)?;
            if let Err(e) = file.persist_noclobber(&target) {
                fs::rename(&old, &target)?;
                return Err(e.error);
            }
        }
        #[cfg(unix)]
        {
            fs::hard_link(&target, &old)?;
            if let Err(e) = file.persist(&target) {
                let _ = fs::remove_file(old);
                return Err(e.error);
            }
        }
        if let Err(error) = launch(&target, id) {
            fs::rename(&old, &target).map_err(|_| {
                io::Error::other(format!(
                    "MangoSnip could not restart. Your previous copy is at {}.",
                    old.display()
                ))
            })?;
            return Err(io::Error::other(format!(
                "Could not restart MangoSnip. The previous version was restored. {error}"
            )));
        }
        Ok(())
    }
}

// The old Windows image may still be locked for a moment. Never accept a
// cleanup path from a command line or the network.
pub(crate) fn cleanup() {
    let Some(id) = env::var(PREVIOUS).ok().and_then(|s| s.parse().ok()) else {
        return;
    };
    let Ok(target) = env::current_exe() else {
        return;
    };
    let old = backup(&target, id);
    std::thread::spawn(move || {
        for _ in 0..50 {
            match fs::remove_file(&old) {
                Ok(()) => break,
                Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn staged(dir: &tempfile::TempDir) -> Staged {
        let target = dir.path().join("My MangoSnip.exe");
        fs::write(&target, b"old").unwrap();
        Staged::write(target, b"new").unwrap()
    }

    #[test]
    fn closing_without_install_or_tampering_leaves_the_original_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let pending = staged(&dir);
        let target = pending.target.clone();
        drop(pending);
        assert_eq!(fs::read(&target).unwrap(), b"old");
        let pending = staged(&dir);
        fs::write(&pending.file, b"bad").unwrap();
        assert!(pending.replace(|_, _| panic!("unverified update")).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"old");
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }

    #[test]
    fn failed_restart_rolls_back_to_original_name_and_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let pending = staged(&dir);
        let target = pending.target.clone();
        let result = pending.replace(|path, id| {
            assert_eq!(fs::read(path)?, b"new");
            assert_eq!(fs::read(backup(path, id))?, b"old");
            Err(io::Error::other("simulated launch failure"))
        });
        assert!(result.is_err());
        assert_eq!(fs::read(target).unwrap(), b"old");
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }
}
