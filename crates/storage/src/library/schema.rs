use crate::Store;
use rusqlite::{Error, Result, params};

impl Store {
    pub(super) fn migrate(&self) -> Result<()> {
        const VERSION: u32 = 6;
        let version = self.schema_version()?;
        match version {
            VERSION => return Ok(()),
            0..=5 => {}
            _ => return Err(Error::InvalidQuery),
        }
        let tx = self.connection.unchecked_transaction()?;
        if version == 0 {
            Self::migrate_library(&tx)?;
        }
        // The original project-tabs branch wrote these tables before
        // user_version was introduced. Keep any existing session intact.
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS open_tabs(
                position INTEGER PRIMARY KEY, id INTEGER NOT NULL UNIQUE,
                project INTEGER REFERENCES projects(id) ON DELETE SET NULL,
                x REAL, y REAL, zoom REAL
            );
            CREATE TABLE IF NOT EXISTS tab_session(
                singleton INTEGER PRIMARY KEY CHECK(singleton=1),
                active INTEGER NOT NULL, last_id INTEGER NOT NULL
            );",
        )?;
        // Alter in place so foreign keys to projects (including open tabs) stay intact.
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('projects') WHERE name='external_thread')",
            [], |r| r.get::<_, bool>(0),
        )? {
            tx.execute_batch(
                "ALTER TABLE projects DROP COLUMN thread_id;
                 ALTER TABLE projects RENAME COLUMN provider TO legacy_provider;
                 ALTER TABLE projects ADD COLUMN provider TEXT;
                 ALTER TABLE projects ADD COLUMN thread_id TEXT
                    CHECK ((provider IS NULL) = (thread_id IS NULL));
                 UPDATE projects SET
                    provider = CASE legacy_provider WHEN 'claude' THEN 'claude_code' ELSE legacy_provider END,
                    thread_id = external_thread
                    WHERE legacy_provider <> 'local' AND external_thread <> '';
                 ALTER TABLE projects DROP COLUMN legacy_provider;
                 ALTER TABLE projects DROP COLUMN external_thread;",
            )?;
        }
        if !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('open_tabs') WHERE name='zoom')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            tx.execute_batch(
                "ALTER TABLE open_tabs ADD COLUMN x REAL;
                 ALTER TABLE open_tabs ADD COLUMN y REAL;
                 ALTER TABLE open_tabs ADD COLUMN zoom REAL;
                 UPDATE open_tabs SET (x,y,zoom) =
                   (SELECT x,y,zoom FROM projects WHERE projects.id=open_tabs.project);",
            )?;
        }
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('frame_metadata') WHERE name='content')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            tx.execute_batch("ALTER TABLE frame_metadata ADD COLUMN snapshot TEXT;
                ALTER TABLE frame_metadata ADD COLUMN points TEXT;
                ALTER TABLE revisions ADD COLUMN snapshot TEXT;
                ALTER TABLE comments ADD COLUMN iteration INTEGER NOT NULL DEFAULT 0;
                ALTER TABLE projects ADD COLUMN files TEXT;
                ALTER TABLE projects ADD COLUMN next_frame INTEGER NOT NULL DEFAULT 0;
                UPDATE projects SET next_frame=COALESCE((SELECT MAX(number)+1 FROM frames WHERE project=projects.id),0);
                UPDATE comments SET iteration=COALESCE((SELECT iteration FROM frame_metadata m WHERE m.project=comments.project AND m.frame=comments.frame),0);
                CREATE TABLE archived_sources(project INTEGER,frame INTEGER,blob TEXT,PRIMARY KEY(project,frame));")?;
            {
                let mut query = tx.prepare(
                    "SELECT project,frame,content FROM frame_metadata WHERE content<>''",
                )?;
                let mut rows = query.query([])?;
                while let Some(row) = rows.next()? {
                    let source: String = row.get(2)?;
                    let key = self.blobs.put(&source)?;
                    tx.execute(
                        "INSERT INTO archived_sources VALUES(?,?,?)",
                        params![row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, key],
                    )?;
                }
            }
            tx.execute_batch("ALTER TABLE frame_metadata DROP COLUMN content;")?;
        }
        if !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('projects') WHERE name='last_commit')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            // The revisions primary key starts with (project,batch). Seed
            // once from surviving history, then keep the counter on deletion.
            tx.execute_batch(
                "ALTER TABLE projects ADD COLUMN last_commit INTEGER NOT NULL DEFAULT 0;
                 UPDATE projects SET last_commit=COALESCE(
                    (SELECT MAX(batch) FROM revisions WHERE project=projects.id),0);",
            )?;
        }
        tx.pragma_update(None, "user_version", VERSION)?;
        self.blobs.commit(tx)
    }

    pub(super) fn migrate_library(tx: &rusqlite::Transaction<'_>) -> Result<()> {
        tx.execute_batch("CREATE TABLE IF NOT EXISTS preferences(singleton INTEGER PRIMARY KEY CHECK(singleton=1), appearance TEXT NOT NULL);
        INSERT OR IGNORE INTO preferences VALUES(1,'system');
        CREATE TABLE IF NOT EXISTS projects(id INTEGER PRIMARY KEY,name TEXT NOT NULL, provider TEXT, thread_id TEXT CHECK ((provider IS NULL) = (thread_id IS NULL)),created INTEGER NOT NULL,x REAL NOT NULL DEFAULT 0,y REAL NOT NULL DEFAULT 0,zoom REAL NOT NULL DEFAULT 1);
        CREATE TABLE IF NOT EXISTS frames(project INTEGER REFERENCES projects(id),number INTEGER,x REAL,y REAL,width REAL,height REAL,PRIMARY KEY(project,number));
        CREATE TABLE IF NOT EXISTS comments(id INTEGER PRIMARY KEY,project INTEGER,frame INTEGER,x REAL,y REAL,body TEXT NOT NULL,FOREIGN KEY(project,frame) REFERENCES frames(project,number));")?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS users(
            id INTEGER PRIMARY KEY, name TEXT NOT NULL CHECK(length(trim(name)) > 0)
        );",
        )?;
        let has_author: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('comments') WHERE name='author_id')",
            [],
            |r| r.get(0),
        )?;
        if !has_author {
            tx.execute_batch(
                "ALTER TABLE comments ADD COLUMN author_id INTEGER REFERENCES users(id);",
            )?;
        }
        let has_name: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('frames') WHERE name='name')",
            [],
            |r| r.get(0),
        )?;
        if !has_name {
            tx.execute_batch("ALTER TABLE frames ADD COLUMN name TEXT;")?;
        }
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS frame_metadata(
                project INTEGER, frame INTEGER, favorite INTEGER NOT NULL DEFAULT 0,
                created INTEGER, updated INTEGER, iteration INTEGER NOT NULL DEFAULT 0, content TEXT NOT NULL DEFAULT '',
                PRIMARY KEY(project,frame), FOREIGN KEY(project,frame) REFERENCES frames(project,number)
            );
            CREATE TABLE IF NOT EXISTS revisions(
                project INTEGER, batch INTEGER, frame INTEGER, created INTEGER NOT NULL,
                iteration INTEGER NOT NULL, message TEXT NOT NULL,
                PRIMARY KEY(project,batch,frame), FOREIGN KEY(project,frame) REFERENCES frames(project,number)
            );
            CREATE TABLE IF NOT EXISTS comment_info(
                id INTEGER PRIMARY KEY REFERENCES comments(id) ON DELETE CASCADE,
                width REAL, height REAL, created INTEGER, solved INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS comments_by_frame ON comments(project,frame);
            CREATE TABLE IF NOT EXISTS comment_counter(singleton INTEGER PRIMARY KEY CHECK(singleton=1), last_id INTEGER NOT NULL);
            INSERT OR IGNORE INTO comment_counter VALUES(1,0);
            UPDATE comment_counter SET last_id=MAX(last_id,COALESCE((SELECT MAX(id) FROM comments),0));
            CREATE TRIGGER IF NOT EXISTS increment_comments AFTER INSERT ON comments
                BEGIN UPDATE comment_counter SET last_id=MAX(last_id,new.id); END;",
        )?;
        Ok(())
    }
}
