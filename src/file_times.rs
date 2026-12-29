//! Set filesystem timestamps from message bounds.
//!
//! We set **mtime** to the last message time and **atime** to the first message time.
//! POSIX `ctime` (inode status change time) cannot be set to an arbitrary value; `atime`
//! is the other portable timestamp `std::fs::File::set_times` can control alongside `mtime`.

use std::fs::{File, FileTimes};
use std::io::{self, Result as IoResult};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local, Utc};

pub fn set_first_last_times(
    path: &Path,
    first: DateTime<Local>,
    last: DateTime<Local>,
) -> IoResult<()> {
    let accessed = datetime_local_to_system_time(first)?;
    let modified = datetime_local_to_system_time(last)?;
    let file = File::options().write(true).open(path)?;
    let times = FileTimes::new()
        .set_accessed(accessed)
        .set_modified(modified);
    file.set_times(times)
}

fn datetime_local_to_system_time(dt: DateTime<Local>) -> IoResult<SystemTime> {
    let utc = dt.with_timezone(&Utc);
    let epoch = DateTime::<Utc>::from(UNIX_EPOCH);
    let delta = utc.signed_duration_since(epoch);
    let std_dur = delta.to_std().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "message timestamp before Unix epoch",
        )
    })?;
    Ok(UNIX_EPOCH + std_dur)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use std::fs;
    use std::time::Duration;

    #[test]
    fn round_trip_epoch() {
        let local = Local.with_ymd_and_hms(2023, 8, 2, 9, 14, 0).unwrap();
        let st = datetime_local_to_system_time(local).unwrap();
        let dur = st.duration_since(UNIX_EPOCH).unwrap();
        assert_eq!(dur.as_secs(), local.timestamp() as u64);
    }

    #[test]
    fn sets_atime_and_mtime_on_temp_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("t.md");
        fs::write(&path, b"x").unwrap();
        let first = Local.with_ymd_and_hms(2020, 1, 2, 3, 4, 5).unwrap();
        let last = Local.with_ymd_and_hms(2021, 6, 7, 8, 9, 10).unwrap();
        set_first_last_times(&path, first, last).unwrap();
        let meta = fs::metadata(&path).unwrap();
        let at = meta.accessed().unwrap();
        let mt = meta.modified().unwrap();
        assert_eq!(at.duration_since(UNIX_EPOCH).unwrap(), first_to_dur(&first));
        assert_eq!(mt.duration_since(UNIX_EPOCH).unwrap(), first_to_dur(&last));
    }

    fn first_to_dur(dt: &DateTime<Local>) -> Duration {
        datetime_local_to_system_time(*dt)
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
    }
}
