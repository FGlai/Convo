use std::{
    env,
    path::{Path, PathBuf},
};

const DATABASE: &str = "convo.sqlite3";
const OLD_DATABASE: &str = "skyview.sqlite3";

fn configured() -> Option<PathBuf> {
    ["CONVO_DATA_DIR", "SKYVIEW_DATA_DIR"]
        .into_iter()
        .filter_map(env::var_os)
        .find(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn user_root() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn preferred(current: PathBuf, legacy: PathBuf) -> PathBuf {
    if matches!(current.try_exists(), Ok(false)) && legacy.exists() {
        legacy
    } else {
        current
    }
}

fn database_in(directory: &Path) -> PathBuf {
    preferred(directory.join(DATABASE), directory.join(OLD_DATABASE))
}

fn in_profile(root: &Path, name: &str, old_name: &str) -> PathBuf {
    preferred(
        root.join("Convo").join(name),
        root.join("Skyview").join(old_name),
    )
}

pub(super) fn database() -> Option<PathBuf> {
    if let Some(directory) = configured() {
        return Some(database_in(&directory));
    }
    let root = user_root()
        .or_else(|| env::var_os("XDG_DATA_HOME").map(PathBuf::from))
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))?;
    Some(in_profile(&root, DATABASE, OLD_DATABASE))
}

pub(super) fn templates() -> PathBuf {
    if let Some(directory) = configured() {
        return directory.join("templates");
    }
    let root = user_root()
        .or_else(|| env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(env::temp_dir);
    in_profile(&root, "templates", "templates")
}

pub(super) fn previous_tool(id: &str) -> Option<&'static str> {
    match id {
        "convo-exam-grades" => Some("skyview-exam-grades"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn new_profiles_use_convo_and_existing_data_is_never_moved() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let new = root.join("Convo").join(DATABASE);
        let old = root.join("Skyview").join(OLD_DATABASE);
        assert_eq!(in_profile(root, DATABASE, OLD_DATABASE), new);
        fs::create_dir_all(root.join("Skyview/templates")).unwrap();
        fs::write(&old, "old").unwrap();
        assert_eq!(in_profile(root, DATABASE, OLD_DATABASE), old);
        assert_eq!(
            in_profile(root, "templates", "templates"),
            root.join("Skyview/templates")
        );
        fs::create_dir_all(root.join("Convo/templates")).unwrap();
        fs::write(&new, "new").unwrap();
        assert_eq!(in_profile(root, DATABASE, OLD_DATABASE), new);
        assert_eq!(
            in_profile(root, "templates", "templates"),
            root.join("Convo/templates")
        );
        assert_eq!(fs::read(&old).unwrap(), b"old");
        assert_eq!(fs::read(&new).unwrap(), b"new");
    }

    #[test]
    fn explicit_profile_prefers_new_database_and_never_escapes_selected_directory() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path();
        assert_eq!(database_in(directory), directory.join(DATABASE));
        fs::write(directory.join(OLD_DATABASE), "old").unwrap();
        assert_eq!(database_in(directory), directory.join(OLD_DATABASE));
        fs::write(directory.join(DATABASE), "new").unwrap();
        assert_eq!(database_in(directory), directory.join(DATABASE));
    }
}
