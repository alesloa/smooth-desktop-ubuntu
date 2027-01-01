//! The threads of T3 Code, from the database it keeps on this computer. Nothing is written there.
use crate::sqlite::Db;
use smooth_core::agents::Row;
use std::ffi::CStr;
use std::fs::metadata;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The folder of T3 Code.
pub fn root() -> Option<PathBuf> {
    std::env::var_os("T3CODE_HOME").map(PathBuf::from).or_else(|| Some(std::env::home_dir()?.join(".t3")))
}
fn database(root: &Path) -> PathBuf {
    root.join("userdata/statev2.sqlite")
}

/// Changes whenever something was written, and costs next to nothing to ask for. `None` when T3 Code has
/// not been used on this computer.
pub fn stamp(root: &Path) -> Option<(u64, SystemTime)> {
    let db = database(root);
    // New entries go to a second file first, which is not there while the program is closed. Never open
    // the database here: closing it again would take away the locks `read` may hold at the same time.
    let m = metadata(db.with_extension("sqlite-wal")).or_else(|_| metadata(&db)).ok()?;
    Some((m.len(), m.modified().ok()?))
}

/// Only what has moved in the last days, and of a conversation nothing but its title.
const THREADS: &CStr = c"
SELECT t.thread_id, t.title,
  (SELECT p.title FROM projection_projects p WHERE p.project_id = t.project_id),
  CASE json_extract(t.payload_json, '$.lineage.relationshipToParent')
    WHEN 'subagent' THEN json_extract(t.payload_json, '$.lineage.parentThreadId') END,
  r.run_id, r.status,
  EXISTS (SELECT 1 FROM orchestration_v2_projection_runs q WHERE q.thread_id = t.thread_id AND q.status = 'queued'),
  (SELECT q.kind FROM orchestration_v2_projection_runtime_requests q
    WHERE q.thread_id = t.thread_id AND q.status = 'pending' ORDER BY q.created_at DESC LIMIT 1),
  (SELECT json_extract(p.payload_json, '$.pendingBackgroundTasks') FROM orchestration_v2_projection_provider_threads p
    WHERE p.provider_thread_id = t.active_provider_thread_id)
FROM orchestration_v2_projection_threads t
LEFT JOIN orchestration_v2_projection_runs r ON r.run_id = (
  SELECT l.run_id FROM orchestration_v2_projection_runs l
  WHERE l.thread_id = t.thread_id AND l.status <> 'queued' ORDER BY l.ordinal DESC LIMIT 1)
WHERE t.updated_at > strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-' || ?1 || ' days')
  AND t.archived_at IS NULL AND t.deleted_at IS NULL";

/// `None` when there is no such database, or one of a version this does not understand.
pub fn read(root: &Path) -> Option<Vec<Row>> {
    let rows = Db::open(&database(root))?.rows(THREADS, 2)?;
    let row = |v: Vec<String>| {
        let [id, title, project, parent, run, status, queued, request, background] = <[String; 9]>::try_from(v).ok()?;
        Some(Row { id, title, project, parent, run, status, queued: queued == "1", request, background })
    };
    rows.into_iter().map(row).collect()
}

/// The address that shows a thread in T3 Code.
pub fn link(root: &Path, thread: &str) -> Option<String> {
    let env = std::fs::read_to_string(root.join("userdata/environment-id")).ok()?;
    let e = smooth_core::search::encode;
    Some(format!("t3code://threads/{}/{}", e(env.trim()), e(thread)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::{c_char, c_int, c_void, CString};
    extern "C" {
        fn sqlite3_open(path: *const c_char, db: *mut *mut c_void) -> c_int;
        fn sqlite3_exec(db: *mut c_void, sql: *const c_char, each: *const c_void, arg: *mut c_void, err: *mut *mut c_char) -> c_int;
        fn sqlite3_close(db: *mut c_void) -> c_int;
    }
    /// The tables of T3 Code as far as they are asked for, kept the way it keeps them.
    const MADE: &CStr = c"PRAGMA journal_mode = WAL;
CREATE TABLE projection_projects (project_id, title);
CREATE TABLE orchestration_v2_projection_threads (thread_id, title, project_id, payload_json, active_provider_thread_id, updated_at, archived_at, deleted_at);
CREATE TABLE orchestration_v2_projection_runs (run_id, thread_id, status, ordinal);
CREATE TABLE orchestration_v2_projection_runtime_requests (thread_id, kind, status, created_at);
CREATE TABLE orchestration_v2_projection_provider_threads (provider_thread_id, payload_json);
INSERT INTO projection_projects VALUES ('p', 'Garden');
INSERT INTO orchestration_v2_projection_threads VALUES
  ('a', 'Water the plants', 'p', '{}', 'x', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), NULL, NULL),
  ('b', 'Helper', 'p', '{\"lineage\":{\"relationshipToParent\":\"subagent\",\"parentThreadId\":\"a\"}}', NULL, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), NULL, NULL),
  ('old', 'Long ago', 'p', '{}', NULL, '2001-01-01T00:00:00.000Z', NULL, NULL),
  ('gone', 'Put away', 'p', '{}', NULL, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'yes', NULL);
INSERT INTO orchestration_v2_projection_runs VALUES ('r1', 'a', 'completed', 1), ('r2', 'a', 'running', 2), ('r3', 'a', 'queued', 3);
INSERT INTO orchestration_v2_projection_runtime_requests VALUES ('b', 'user_input', 'pending', '1'), ('a', 'command', 'resolved', '2');
INSERT INTO orchestration_v2_projection_provider_threads VALUES ('x', '{\"pendingBackgroundTasks\":[{\"kind\":\"command\"}]}');";

    #[test]
    fn reads_the_threads_while_their_owner_writes() {
        let root = std::env::temp_dir().join(format!("smooth-agents-{}", std::process::id()));
        std::fs::create_dir_all(root.join("userdata")).unwrap();
        assert!(stamp(&root).is_none() && read(&root).is_none() && link(&root, "a").is_none());
        let path = CString::new(database(&root).to_str().unwrap()).unwrap();
        let mut db = std::ptr::null_mut();
        let run = |db, sql: &CStr| unsafe { sqlite3_exec(db, sql.as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut()) };
        assert_eq!(unsafe { sqlite3_open(path.as_ptr(), &mut db) }, 0);
        assert_eq!(run(db, MADE), 0);
        let before = stamp(&root).unwrap();
        // Half way through a change nobody has to wait for the other.
        assert_eq!(run(db, c"BEGIN IMMEDIATE; UPDATE orchestration_v2_projection_threads SET title = 'New' WHERE thread_id = 'a'"), 0);
        let mut rows = read(&root).unwrap();
        assert_eq!(run(db, c"COMMIT"), 0);
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        let (id, project, status) = ("a".into(), "Garden".into(), "running".into());
        let a = Row { id, title: "Water the plants".into(), project, run: "r2".into(), status, queued: true, background: r#"[{"kind":"command"}]"#.into(), ..Default::default() };
        let b = Row { id: "b".into(), title: "Helper".into(), project: "Garden".into(), parent: "a".into(), request: "user_input".into(), ..Default::default() };
        assert_eq!(rows, [a, b]);
        assert_ne!(stamp(&root).unwrap(), before);
        assert_eq!(unsafe { sqlite3_close(db) }, 0);
        assert!(read(&root).unwrap().iter().any(|r| r.title == "New"), "also when its owner is closed");
        std::fs::write(root.join("userdata/environment-id"), "e 1\n").unwrap();
        assert_eq!(link(&root, "a").unwrap(), "t3code://threads/e%201/a");
        std::fs::remove_dir_all(root).unwrap();
    }
}
