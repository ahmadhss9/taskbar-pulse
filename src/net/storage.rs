use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
};

pub fn path(name: &str) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(path) = TEST_ROOT.with_borrow(|root| root.as_ref().map(|root| root.join(name))) {
        return Some(path);
    }
    Some(
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("TaskbarMediaNetSpeed")
            .join("NetSpeed")
            .join(name),
    )
}

#[cfg(test)]
thread_local! {
    static TEST_ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub struct TestRoot(PathBuf);

#[cfg(test)]
impl TestRoot {
    pub fn new() -> Self {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("netspeed-test-{}-{unique}", std::process::id()));
        fs::create_dir(&path).unwrap();
        TEST_ROOT.with_borrow_mut(|root| *root = Some(path.clone()));
        Self(path)
    }
}

#[cfg(test)]
impl Drop for TestRoot {
    fn drop(&mut self) {
        TEST_ROOT.with_borrow_mut(|root| *root = None);
        for name in [
            "session.json",
            "previous-session.json",
            "session.tmp",
            "previous-session.tmp",
        ] {
            let _ = fs::remove_file(self.0.join(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

pub fn read<T: DeserializeOwned>(name: &str) -> Option<T> {
    serde_json::from_slice(&fs::read(path(name)?).ok()?).ok()
}

pub fn write<T: Serialize>(name: &str, value: &T) -> io::Result<()> {
    let path = path(name).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA"))?;
    let temp = path.with_extension("tmp");
    fs::create_dir_all(path.parent().expect("NetSpeed storage parent"))?;
    let mut file = fs::File::create(&temp)?;
    serde_json::to_writer_pretty(&mut file, value)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    drop(file);
    fs::rename(temp, path)
}
