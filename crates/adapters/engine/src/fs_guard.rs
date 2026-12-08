//! Prevent OpenDAL's filesystem backend from creating missing directories.

use std::path::{Path, PathBuf};

use rustic_backend::BackendOptions;
use rustic_backend::SupportedBackend;
use rustic_backend::util::location_to_type_and_path;

/// Checks both halves before either backend can create a directory. Create
/// may make the repository root, but its separate atomic-write directory must
/// already exist, just as it must for every other operation.
pub(crate) fn missing_directory(options: &BackendOptions, create: bool) -> Option<PathBuf> {
    let cold = options
        .repository
        .as_deref()
        .map(|location| (location, &options.options_cold));
    let hot = options
        .repo_hot
        .as_deref()
        .map(|location| (location, &options.options_hot));
    cold.into_iter().chain(hot).find_map(|(location, half)| {
        let Ok((SupportedBackend::OpenDAL, service)) = location_to_type_and_path(location) else {
            return None;
        };
        if !service.as_str().split(':').next().is_some_and(is_fs) {
            return None;
        }
        let option = |name| half.get(name).or_else(|| options.options.get(name));
        let root = (!create).then(|| option("root")).flatten();
        root.into_iter()
            .chain(option("atomic_write_dir"))
            .map(Path::new)
            .find(|path| !path.is_dir())
            .map(Path::to_path_buf)
    })
}

/// OpenDAL registers `file` as an alias of its `fs` service.
pub(crate) fn is_fs(scheme: &str) -> bool {
    scheme.eq_ignore_ascii_case("fs") || scheme.eq_ignore_ascii_case("file")
}
