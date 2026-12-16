//! The views of the hub's Recovery Kit, in the data folder (§11; §16,
//! decision 120, "The recovery key"), behind the `KitViews` port. The
//! daemon's kit page and `ladderback recovery-kit`, which runs beside the
//! daemon, both record a view, so each change is made under a lock on
//! [`LOCK_FILE`] and the file is replaced whole by a rename. One line per
//! view, oldest first: `told` or `untold`, the way, the time, the peer
//! address or `-`, and `admin` or `user:<name>`; a confirmation of the kit
//! is a line that ends in `confirmed`. It holds nothing of the seed. The
//! lock is unlocked before its file closes (decision 58, amended
//! 2026-12-16).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use app::ports::{HeldKitViews, KitViews, KitViewsError};
use async_trait::async_trait;
use domain::Timestamp;
use domain::fleet::{KitAct, KitView, KitViewer, KitWay, MAX_UNTOLD_KIT_VIEWS, OsUserName};
use uuid::Uuid;

use crate::agent_id::sync_dir;
use crate::locked_file::LockedFile;

/// The file of views in the data folder.
pub const VIEWS_FILE: &str = "hub-recovery-kit-views";

/// The file whose lock each change of the views holds.
pub const LOCK_FILE: &str = "hub-recovery-kit-views.lock";

/// The most bytes the file may have: a line is under 200 bytes, and the
/// file holds at most [`MAX_UNTOLD_KIT_VIEWS`] and one told.
const MAX_FILE_BYTES: usize = 64 * 1024;

/// The views of the kit in one data folder.
#[derive(Debug)]
pub struct FileKitViews {
    folder: PathBuf,
}

impl FileKitViews {
    /// The views in `data_dir`, which is made when they are first written.
    pub fn in_data_dir(data_dir: &Path) -> Self {
        Self {
            folder: data_dir.to_owned(),
        }
    }

    /// Runs `change` on the views under the lock, off the async runtime,
    /// and writes what it leaves.
    async fn change(
        &self,
        change: impl FnOnce(&mut Vec<Line>) + Send + 'static,
    ) -> Result<(), KitViewsError> {
        let folder = self.folder.clone();
        blocking(move || {
            let _lock = locked(&folder)?;
            changed(&folder, change)
        })
        .await
    }

    /// The views as the file holds them, off the async runtime.
    async fn lines(&self) -> Result<Vec<Line>, KitViewsError> {
        let folder = self.folder.clone();
        blocking(move || read(&folder)).await
    }
}

/// One view and whether it was told.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Line {
    told: bool,
    view: KitView,
}

#[async_trait]
impl KitViews for FileKitViews {
    async fn record(&self, view: KitView) -> Result<(), KitViewsError> {
        self.change(move |lines| lines.push(Line { told: false, view }))
            .await
    }

    async fn untold(&self) -> Result<Vec<KitView>, KitViewsError> {
        Ok(self
            .lines()
            .await?
            .into_iter()
            .filter(|line| !line.told)
            .map(|line| line.view)
            .collect())
    }

    async fn told(&self, views: &[KitView]) -> Result<(), KitViewsError> {
        let views = views.to_vec();
        self.change(move |lines| {
            for view in &views {
                if let Some(line) = lines
                    .iter_mut()
                    .find(|line| !line.told && line.view == *view)
                {
                    line.told = true;
                }
            }
        })
        .await
    }

    async fn last(&self) -> Result<Option<KitView>, KitViewsError> {
        Ok(self
            .lines()
            .await?
            .into_iter()
            .rev()
            .find(|line| line.view.act == KitAct::Viewed)
            .map(|line| line.view))
    }

    async fn held(&self) -> Result<Box<dyn HeldKitViews + '_>, KitViewsError> {
        let folder = self.folder.clone();
        let lock = blocking(move || locked(&folder)).await?;
        Ok(Box::new(Held {
            folder: self.folder.clone(),
            _lock: lock,
        }))
    }
}

/// The views while this process holds the lock, let go of when dropped.
struct Held {
    folder: PathBuf,
    _lock: LockedFile,
}

#[async_trait]
impl HeldKitViews for Held {
    async fn record(&mut self, view: KitView) -> Result<(), KitViewsError> {
        let folder = self.folder.clone();
        blocking(move || changed(&folder, move |lines| lines.push(Line { told: false, view })))
            .await
    }

    async fn untold(&mut self) -> Result<Vec<KitView>, KitViewsError> {
        let folder = self.folder.clone();
        blocking(move || read(&folder)).await.map(|lines| {
            lines
                .into_iter()
                .filter(|line| !line.told)
                .map(|line| line.view)
                .collect()
        })
    }
}

/// The lock on the views in `folder`, which is made when missing, held
/// until the file returned is dropped. It waits while another holds it.
fn locked(folder: &Path) -> Result<LockedFile, KitViewsError> {
    fs::create_dir_all(folder).map_err(|error| unavailable(&error))?;
    let lock = private()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join(LOCK_FILE))
        .map_err(|error| unavailable(&error))?;
    lock.lock().map_err(|error| unavailable(&error))?;
    Ok(LockedFile::new(lock))
}

/// Runs `change` on the views in `folder`, whose lock is held, and writes
/// what it leaves.
fn changed(folder: &Path, change: impl FnOnce(&mut Vec<Line>)) -> Result<(), KitViewsError> {
    let mut lines = read(folder)?;
    change(&mut lines);
    kept(&mut lines);
    write(folder, &lines)
}

/// Keeps the views not yet told, the newest [`MAX_UNTOLD_KIT_VIEWS`] of
/// them, and the last view, told or not, which a confirmation never is.
fn kept(lines: &mut Vec<Line>) {
    let last = lines
        .iter()
        .rposition(|line| line.view.act == KitAct::Viewed)
        .unwrap_or(usize::MAX);
    let mut untold = lines.iter().filter(|line| !line.told).count();
    let mut index = 0;
    lines.retain(|line| {
        let is_last = index == last;
        index += 1;
        if line.told {
            return is_last;
        }
        if untold > MAX_UNTOLD_KIT_VIEWS && !is_last {
            untold -= 1;
            return false;
        }
        true
    });
}

/// The views the file in `folder` holds, oldest first: none when there is
/// no file. More than [`MAX_FILE_BYTES`], or a line that isn't a view, is
/// damage.
fn read(folder: &Path) -> Result<Vec<Line>, KitViewsError> {
    let opened = match File::open(folder.join(VIEWS_FILE)) {
        Ok(opened) => opened,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(unavailable(&error)),
    };
    let mut text = String::new();
    opened
        .take(u64::try_from(MAX_FILE_BYTES + 1).unwrap_or(u64::MAX))
        .read_to_string(&mut text)
        .map_err(|_| KitViewsError::Damaged)?;
    if text.len() > MAX_FILE_BYTES {
        return Err(KitViewsError::Damaged);
    }
    text.lines()
        .map(|line| parse(line).ok_or(KitViewsError::Damaged))
        .collect()
}

/// Replaces the file in `folder` with `lines`, whole.
fn write(folder: &Path, lines: &[Line]) -> Result<(), KitViewsError> {
    let text: String = lines
        .iter()
        .map(|line| format!("{}\n", text(line)))
        .collect();
    let staged = folder.join(format!("{VIEWS_FILE}.{}.tmp", Uuid::now_v7().simple()));
    let written = (|| {
        let mut file = private().write(true).create_new(true).open(&staged)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&staged, folder.join(VIEWS_FILE))?;
        sync_dir(folder)
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&staged);
        return Err(unavailable(&error));
    }
    Ok(())
}

/// The line of `line`.
fn text(line: &Line) -> String {
    let view = &line.view;
    let told = if line.told { "told" } else { "untold" };
    let peer = view
        .peer
        .map_or_else(|| "-".to_owned(), |peer| peer.to_string());
    let viewer = match &view.viewer {
        KitViewer::Admin => "admin".to_owned(),
        KitViewer::OsUser(user) => format!("user:{}", user.as_str()),
    };
    let act = match view.act {
        KitAct::Viewed => "",
        KitAct::Confirmed => " confirmed",
    };
    format!(
        "{told} {} {} {peer} {viewer}{act}",
        view.way.name(),
        view.at
    )
}

/// The view `line` holds, or `None` when it holds none.
fn parse(line: &str) -> Option<Line> {
    let mut words = line.split(' ');
    let told = match words.next()? {
        "told" => true,
        "untold" => false,
        _ => return None,
    };
    let way = KitWay::parse(words.next()?)?;
    let at = words.next()?.parse::<Timestamp>().ok()?;
    let peer = match words.next()? {
        "-" => None,
        peer => Some(peer.parse::<IpAddr>().ok()?),
    };
    let viewer = match words.next()? {
        "admin" => KitViewer::Admin,
        viewer => KitViewer::OsUser(OsUserName::parse(viewer.strip_prefix("user:")?)?),
    };
    let act = match words.next() {
        None => KitAct::Viewed,
        Some("confirmed") => KitAct::Confirmed,
        Some(_) => return None,
    };
    if words.next().is_some() {
        return None;
    }
    Some(Line {
        told,
        view: KitView {
            act,
            way,
            at,
            viewer,
            peer,
        },
    })
}

/// Options that make a file its owner's alone.
fn private() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

fn unavailable(error: &io::Error) -> KitViewsError {
    KitViewsError::Unavailable {
        detail: error.to_string(),
    }
}

/// Runs `work` where blocking is allowed.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, KitViewsError> + Send + 'static,
) -> Result<T, KitViewsError> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|error| Err(unavailable(&io::Error::other(error.to_string()))))
}

#[cfg(test)]
mod tests;
