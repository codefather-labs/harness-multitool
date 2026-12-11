//! PostgreSQL storage adapter for multitool journal, mind maps and flowcharts (CON-231, IF-28).

use harness_journal::{
    AdapterConfig, CounterKind, CrossLink, FullChain, FullFlagState, FullMap, FullMapEdge,
    FullMapNode, FullMapSummary, StorageBackend, StoredEntry, query_terms,
};
use postgres::{Client, NoTls};
use serde_json::{Value, json};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS mt_projects (
    project    TEXT PRIMARY KEY,
    rev        BIGINT NOT NULL DEFAULT 0,
    entry_seq  BIGINT NOT NULL DEFAULT 0,
    map_seq    BIGINT NOT NULL DEFAULT 0,
    node_seq   BIGINT NOT NULL DEFAULT 0,
    edge_seq   BIGINT NOT NULL DEFAULT 0,
    xlink_seq  BIGINT NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS mt_entries (
    project         TEXT NOT NULL,
    id              BIGINT NOT NULL,
    created_at      BIGINT NOT NULL,
    category        TEXT NOT NULL,
    body            TEXT NOT NULL,
    sha256          TEXT NOT NULL,
    salience        TEXT NOT NULL,
    agent           TEXT,
    agent_id        TEXT,
    session_id      TEXT,
    feature         TEXT,
    source_artifact TEXT,
    member          TEXT,
    tags_text       TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (project, id)
);
CREATE INDEX IF NOT EXISTS mt_entries_dedup_idx ON mt_entries (project, sha256, category, created_at DESC);
CREATE INDEX IF NOT EXISTS mt_entries_fts_idx ON mt_entries USING GIN (
    to_tsvector('simple', body || ' ' || category || ' ' || tags_text || ' ' || COALESCE(feature, ''))
);
CREATE TABLE IF NOT EXISTS mt_entry_tags (
    project  TEXT NOT NULL,
    entry_id BIGINT NOT NULL,
    ord      INT NOT NULL,
    tag      TEXT NOT NULL,
    PRIMARY KEY (project, entry_id, tag)
);
CREATE TABLE IF NOT EXISTS mt_entry_flags (
    project    TEXT NOT NULL,
    entry_id   BIGINT NOT NULL,
    flag       TEXT NOT NULL,
    open       BOOLEAN NOT NULL,
    set_at     BIGINT NOT NULL,
    closed_at  BIGINT,
    closed_by  TEXT,
    resolution TEXT,
    PRIMARY KEY (project, entry_id, flag)
);
CREATE TABLE IF NOT EXISTS mt_entry_proofs (
    project  TEXT NOT NULL,
    entry_id BIGINT NOT NULL,
    ord      INT NOT NULL,
    proof    TEXT NOT NULL,
    PRIMARY KEY (project, entry_id, proof)
);
CREATE TABLE IF NOT EXISTS mt_entry_links (
    project TEXT NOT NULL,
    from_id BIGINT NOT NULL,
    to_id   BIGINT NOT NULL,
    kind    TEXT NOT NULL,
    PRIMARY KEY (project, from_id, to_id, kind)
);
CREATE INDEX IF NOT EXISTS mt_entry_links_to_idx ON mt_entry_links (project, to_id);
CREATE TABLE IF NOT EXISTS mt_entry_subjects (
    project  TEXT NOT NULL,
    entry_id BIGINT NOT NULL,
    subject  TEXT NOT NULL,
    kind     TEXT NOT NULL,
    PRIMARY KEY (project, entry_id, subject)
);
CREATE INDEX IF NOT EXISTS mt_entry_subjects_sub_idx ON mt_entry_subjects (project, subject);
CREATE TABLE IF NOT EXISTS mt_maps (
    project    TEXT NOT NULL,
    id         BIGINT NOT NULL,
    title      TEXT NOT NULL,
    owner_nick TEXT NOT NULL,
    owner_host TEXT,
    state      TEXT NOT NULL,
    shared     BOOLEAN NOT NULL,
    layout     TEXT NOT NULL,
    direction  TEXT NOT NULL,
    root       BIGINT NOT NULL,
    node_count BIGINT NOT NULL,
    open_nodes BIGINT NOT NULL,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    chains     JSONB NOT NULL DEFAULT '[]'::jsonb,
    PRIMARY KEY (project, id)
);
CREATE TABLE IF NOT EXISTS mt_map_nodes (
    project   TEXT NOT NULL,
    map_id    BIGINT NOT NULL,
    id        BIGINT NOT NULL,
    parent_id BIGINT,
    kind      TEXT NOT NULL,
    text      TEXT NOT NULL,
    state     TEXT NOT NULL,
    ord       INT NOT NULL,
    refs      JSONB NOT NULL DEFAULT '[]'::jsonb,
    author    TEXT,
    member    TEXT,
    PRIMARY KEY (project, id)
);
CREATE INDEX IF NOT EXISTS mt_map_nodes_map_idx ON mt_map_nodes (project, map_id, ord);
CREATE TABLE IF NOT EXISTS mt_map_edges (
    project   TEXT NOT NULL,
    map_id    BIGINT NOT NULL,
    id        BIGINT NOT NULL,
    from_node BIGINT NOT NULL,
    to_node   BIGINT NOT NULL,
    label     TEXT NOT NULL,
    refs      JSONB NOT NULL DEFAULT '[]'::jsonb,
    PRIMARY KEY (project, id)
);
CREATE INDEX IF NOT EXISTS mt_map_edges_map_idx ON mt_map_edges (project, map_id);
CREATE TABLE IF NOT EXISTS mt_map_xlinks (
    project   TEXT NOT NULL,
    id        BIGINT NOT NULL,
    from_map  BIGINT NOT NULL,
    from_node BIGINT NOT NULL,
    to_map    BIGINT NOT NULL,
    to_node   BIGINT NOT NULL,
    label     TEXT NOT NULL,
    PRIMARY KEY (project, id),
    UNIQUE (project, from_node, to_node, label)
);
";

struct PostgresBackend {
    client: Option<Client>,
    last_cfg: Option<AdapterConfig>,
}

impl PostgresBackend {
    fn new() -> Self {
        PostgresBackend { client: None, last_cfg: None }
    }

    fn client(&mut self) -> Result<&mut Client, String> {
        self.client.as_mut().ok_or_else(|| "PostgreSQL client is not connected".to_string())
    }

    fn ensure_project_row(&mut self, project: &str) -> Result<(), String> {
        self.client()?
            .execute(
                "INSERT INTO mt_projects (project) VALUES ($1) ON CONFLICT (project) DO NOTHING",
                &[&project],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn seq_col(kind: CounterKind) -> &'static str {
        match kind {
            CounterKind::Entry => "entry_seq",
            CounterKind::Map => "map_seq",
            CounterKind::Node => "node_seq",
            CounterKind::Edge => "edge_seq",
            CounterKind::CrossLink => "xlink_seq",
        }
    }

    fn load_entry_children(c: &mut Client, project: &str, entry: &mut StoredEntry) -> Result<(), String> {
        let tag_rows = c
            .query(
                "SELECT tag FROM mt_entry_tags WHERE project = $1 AND entry_id = $2 ORDER BY ord ASC",
                &[&project, &entry.id],
            )
            .map_err(|e| e.to_string())?;
        entry.tags = tag_rows.into_iter().map(|r| r.get(0)).collect();

        let flag_rows = c
            .query(
                "SELECT flag, open, set_at, closed_at, closed_by, resolution FROM mt_entry_flags WHERE project = $1 AND entry_id = $2",
                &[&project, &entry.id],
            )
            .map_err(|e| e.to_string())?;
        entry.flags = flag_rows
            .into_iter()
            .map(|r| FullFlagState {
                flag: r.get(0),
                open: r.get(1),
                set_at: r.get(2),
                closed_at: r.get(3),
                closed_by: r.get(4),
                resolution: r.get(5),
            })
            .collect();

        let proof_rows = c
            .query(
                "SELECT proof FROM mt_entry_proofs WHERE project = $1 AND entry_id = $2 ORDER BY ord ASC",
                &[&project, &entry.id],
            )
            .map_err(|e| e.to_string())?;
        entry.proofs = proof_rows.into_iter().map(|r| r.get(0)).collect();
        Ok(())
    }

    fn row_to_stored(r: &postgres::Row) -> StoredEntry {
        StoredEntry {
            id: r.get(0),
            created_at: r.get(1),
            category: r.get(2),
            body: r.get(3),
            sha256: r.get(4),
            salience: r.get(5),
            agent: r.get(6),
            agent_id: r.get(7),
            session_id: r.get(8),
            feature: r.get(9),
            source_artifact: r.get(10),
            member: r.get(11),
            tags: Vec::new(),
            flags: Vec::new(),
            proofs: Vec::new(),
        }
    }
}

impl StorageBackend for PostgresBackend {
    fn connect(&mut self, config: &AdapterConfig) -> Result<(), String> {
        let needs_reconnect = self.client.as_ref().is_none_or(Client::is_closed)
            || self.last_cfg.as_ref() != Some(config);
        if !needs_reconnect {
            return Ok(());
        }
        let raw_url = config
            .url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("postgres://127.0.0.1:5432");
        let normalized = if raw_url.contains("://") {
            raw_url.to_string()
        } else {
            format!("postgres://{raw_url}")
        };
        let mut pg_cfg: postgres::Config = normalized
            .parse()
            .map_err(|e| format!("invalid PostgreSQL URL `{raw_url}`: {e}"))?;
        if let Some(u) = config.user.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            pg_cfg.user(u);
        } else if pg_cfg.get_user().is_none() {
            pg_cfg.user("postgres");
        }
        if let Some(pw) = config.password.as_deref().filter(|s| !s.is_empty()) {
            pg_cfg.password(pw);
        }
        if let Some(db) = config.database.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            pg_cfg.dbname(db);
        } else if pg_cfg.get_dbname().is_none() {
            pg_cfg.dbname("postgres");
        }
        let mut client = pg_cfg
            .connect(NoTls)
            .map_err(|e| format!("connecting to PostgreSQL: {e}"))?;
        client
            .batch_execute(SCHEMA)
            .map_err(|e| format!("applying PostgreSQL schema: {e}"))?;
        self.client = Some(client);
        self.last_cfg = Some(config.clone());
        Ok(())
    }

    fn has_project(&mut self, project: &str) -> Result<bool, String> {
        let c = self.client()?;
        let entries: i64 = c
            .query_one("SELECT COUNT(*) FROM mt_entries WHERE project = $1", &[&project])
            .map_err(|e| e.to_string())?
            .get(0);
        if entries > 0 {
            return Ok(true);
        }
        let maps: i64 = c
            .query_one("SELECT COUNT(*) FROM mt_maps WHERE project = $1", &[&project])
            .map_err(|e| e.to_string())?
            .get(0);
        Ok(maps > 0)
    }

    fn version(&mut self, project: &str) -> Result<String, String> {
        let rows = self
            .client()?
            .query("SELECT rev FROM mt_projects WHERE project = $1", &[&project])
            .map_err(|e| e.to_string())?;
        Ok(rows.first().map_or_else(|| "0".into(), |r| r.get::<_, i64>(0).to_string()))
    }

    fn bump_version(&mut self, project: &str) -> Result<(), String> {
        self.ensure_project_row(project)?;
        self.client()?
            .execute("UPDATE mt_projects SET rev = rev + 1 WHERE project = $1", &[&project])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn next_id(&mut self, project: &str, kind: CounterKind) -> Result<i64, String> {
        self.ensure_project_row(project)?;
        let col = Self::seq_col(kind);
        let row = self
            .client()?
            .query_one(
                &format!("UPDATE mt_projects SET {col} = {col} + 1 WHERE project = $1 RETURNING {col}"),
                &[&project],
            )
            .map_err(|e| e.to_string())?;
        Ok(row.get(0))
    }

    fn ensure_min_id(&mut self, project: &str, kind: CounterKind, min_id: i64) -> Result<(), String> {
        self.ensure_project_row(project)?;
        let col = Self::seq_col(kind);
        self.client()?
            .execute(
                &format!("UPDATE mt_projects SET {col} = GREATEST({col}, $2) WHERE project = $1"),
                &[&project, &min_id],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn put_entry(&mut self, project: &str, entry: &StoredEntry) -> Result<(), String> {
        self.ensure_project_row(project)?;
        let c = self.client()?;
        let mut tx = c.transaction().map_err(|e| e.to_string())?;
        let tags_text = entry.tags.join(" ");
        tx.execute(
            "INSERT INTO mt_entries (
                project, id, created_at, category, body, sha256, salience,
                agent, agent_id, session_id, feature, source_artifact, member, tags_text
            ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)
            ON CONFLICT (project, id) DO UPDATE SET
                created_at = EXCLUDED.created_at,
                category = EXCLUDED.category,
                body = EXCLUDED.body,
                sha256 = EXCLUDED.sha256,
                salience = EXCLUDED.salience,
                agent = EXCLUDED.agent,
                agent_id = EXCLUDED.agent_id,
                session_id = EXCLUDED.session_id,
                feature = EXCLUDED.feature,
                source_artifact = EXCLUDED.source_artifact,
                member = EXCLUDED.member,
                tags_text = EXCLUDED.tags_text",
            &[
                &project,
                &entry.id,
                &entry.created_at,
                &entry.category,
                &entry.body,
                &entry.sha256,
                &entry.salience,
                &entry.agent,
                &entry.agent_id,
                &entry.session_id,
                &entry.feature,
                &entry.source_artifact,
                &entry.member,
                &tags_text,
            ],
        )
        .map_err(|e| e.to_string())?;

        tx.execute("DELETE FROM mt_entry_tags WHERE project = $1 AND entry_id = $2", &[&project, &entry.id])
            .map_err(|e| e.to_string())?;
        for (i, tag) in entry.tags.iter().enumerate() {
            let ord = i as i32;
            tx.execute(
                "INSERT INTO mt_entry_tags (project, entry_id, ord, tag) VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING",
                &[&project, &entry.id, &ord, tag],
            )
            .map_err(|e| e.to_string())?;
        }

        tx.execute("DELETE FROM mt_entry_flags WHERE project = $1 AND entry_id = $2", &[&project, &entry.id])
            .map_err(|e| e.to_string())?;
        for f in &entry.flags {
            tx.execute(
                "INSERT INTO mt_entry_flags (project, entry_id, flag, open, set_at, closed_at, closed_by, resolution)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
                &[&project, &entry.id, &f.flag, &f.open, &f.set_at, &f.closed_at, &f.closed_by, &f.resolution],
            )
            .map_err(|e| e.to_string())?;
        }

        tx.execute("DELETE FROM mt_entry_proofs WHERE project = $1 AND entry_id = $2", &[&project, &entry.id])
            .map_err(|e| e.to_string())?;
        for (i, proof) in entry.proofs.iter().enumerate() {
            let ord = i as i32;
            tx.execute(
                "INSERT INTO mt_entry_proofs (project, entry_id, ord, proof) VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING",
                &[&project, &entry.id, &ord, proof],
            )
            .map_err(|e| e.to_string())?;
        }

        tx.commit().map_err(|e| e.to_string())
    }

    fn get_entry(&mut self, project: &str, id: i64) -> Result<Option<StoredEntry>, String> {
        let c = self.client()?;
        let rows = c
            .query(
                "SELECT id, created_at, category, body, sha256, salience, agent, agent_id, session_id, feature, source_artifact, member
                 FROM mt_entries WHERE project = $1 AND id = $2",
                &[&project, &id],
            )
            .map_err(|e| e.to_string())?;
        let Some(row) = rows.first() else { return Ok(None) };
        let mut entry = Self::row_to_stored(row);
        Self::load_entry_children(c, project, &mut entry)?;
        Ok(Some(entry))
    }

    fn all_entries(&mut self, project: &str) -> Result<Vec<StoredEntry>, String> {
        let c = self.client()?;
        let rows = c
            .query(
                "SELECT id, created_at, category, body, sha256, salience, agent, agent_id, session_id, feature, source_artifact, member
                 FROM mt_entries WHERE project = $1 ORDER BY created_at DESC, id DESC",
                &[&project],
            )
            .map_err(|e| e.to_string())?;
        let mut out = Vec::with_capacity(rows.len());
        for r in &rows {
            let mut e = Self::row_to_stored(r);
            Self::load_entry_children(c, project, &mut e)?;
            out.push(e);
        }
        Ok(out)
    }

    fn find_dedup(&mut self, project: &str, sha256: &str, category: &str, since_secs: i64) -> Result<Option<i64>, String> {
        let rows = self
            .client()?
            .query(
                "SELECT id FROM mt_entries WHERE project = $1 AND sha256 = $2 AND category = $3 AND created_at >= $4 ORDER BY id DESC LIMIT 1",
                &[&project, &sha256, &category, &since_secs],
            )
            .map_err(|e| e.to_string())?;
        Ok(rows.first().map(|r| r.get(0)))
    }

    fn put_link(&mut self, project: &str, from_id: i64, to_id: i64, kind: &str) -> Result<bool, String> {
        let changed = self
            .client()?
            .execute(
                "INSERT INTO mt_entry_links (project, from_id, to_id, kind) VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING",
                &[&project, &from_id, &to_id, &kind],
            )
            .map_err(|e| e.to_string())?;
        Ok(changed > 0)
    }

    fn remove_link(&mut self, project: &str, from_id: i64, to_id: i64, kind: &str) -> Result<bool, String> {
        let changed = self
            .client()?
            .execute(
                "DELETE FROM mt_entry_links WHERE project = $1 AND from_id = $2 AND to_id = $3 AND kind = $4",
                &[&project, &from_id, &to_id, &kind],
            )
            .map_err(|e| e.to_string())?;
        Ok(changed > 0)
    }

    fn links_of(&mut self, project: &str, id: i64) -> Result<Vec<(String, String, i64)>, String> {
        let rows = self
            .client()?
            .query(
                "SELECT kind, 'out' AS dir, to_id AS other FROM mt_entry_links WHERE project = $1 AND from_id = $2
                 UNION ALL
                 SELECT kind, 'in' AS dir, from_id AS other FROM mt_entry_links WHERE project = $1 AND to_id = $2",
                &[&project, &id],
            )
            .map_err(|e| e.to_string())?;
        Ok(rows.into_iter().map(|r| (r.get(0), r.get(1), r.get(2))).collect())
    }

    fn put_subjects(&mut self, project: &str, entry_id: i64, subs: &[(String, String)]) -> Result<(), String> {
        let c = self.client()?;
        c.execute(
            "DELETE FROM mt_entry_subjects WHERE project = $1 AND entry_id = $2",
            &[&project, &entry_id],
        )
        .map_err(|e| e.to_string())?;
        for (sub, kind) in subs {
            c.execute(
                "INSERT INTO mt_entry_subjects (project, entry_id, subject, kind) VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING",
                &[&project, &entry_id, sub, kind],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn subject_entries(&mut self, project: &str, subject: &str) -> Result<Vec<i64>, String> {
        let rows = self
            .client()?
            .query(
                "SELECT entry_id FROM mt_entry_subjects WHERE project = $1 AND subject = $2 ORDER BY entry_id ASC",
                &[&project, &subject],
            )
            .map_err(|e| e.to_string())?;
        Ok(rows.into_iter().map(|r| r.get(0)).collect())
    }

    fn entry_subjects(&mut self, project: &str, entry_id: i64) -> Result<Vec<String>, String> {
        let rows = self
            .client()?
            .query(
                "SELECT subject FROM mt_entry_subjects WHERE project = $1 AND entry_id = $2",
                &[&project, &entry_id],
            )
            .map_err(|e| e.to_string())?;
        Ok(rows.into_iter().map(|r| r.get(0)).collect())
    }

    fn entry_count(&mut self, project: &str) -> Result<usize, String> {
        let count: i64 = self
            .client()?
            .query_one("SELECT COUNT(*) FROM mt_entries WHERE project = $1", &[&project])
            .map_err(|e| e.to_string())?
            .get(0);
        Ok(count.max(0) as usize)
    }

    fn search_lexical(&mut self, project: &str, query: &str, limit: usize) -> Result<Vec<(i64, f64)>, String> {
        let terms = query_terms(query);
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let ts_terms: Vec<String> = terms
            .iter()
            .map(|t| t.replace('\'', ""))
            .filter(|t| !t.is_empty())
            .map(|t| format!("'{t}':*"))
            .collect();
        if ts_terms.is_empty() {
            return Ok(Vec::new());
        }
        let ts_expr = ts_terms.join(" | ");
        let lim = limit as i64;
        let rows = self
            .client()?
            .query(
                "SELECT id,
                        ts_rank_cd(
                            to_tsvector('simple', body || ' ' || category || ' ' || tags_text || ' ' || COALESCE(feature, '')),
                            to_tsquery('simple', $2)
                        )::FLOAT8 AS score
                 FROM mt_entries
                 WHERE project = $1
                   AND to_tsvector('simple', body || ' ' || category || ' ' || tags_text || ' ' || COALESCE(feature, ''))
                       @@ to_tsquery('simple', $2)
                 ORDER BY score DESC, id DESC
                 LIMIT $3",
                &[&project, &ts_expr, &lim],
            )
            .map_err(|e| e.to_string())?;
        Ok(rows.into_iter().map(|r| (r.get(0), r.get(1))).collect())
    }

    fn put_map(&mut self, project: &str, map: &FullMap) -> Result<(), String> {
        self.ensure_project_row(project)?;
        let c = self.client()?;
        let mut tx = c.transaction().map_err(|e| e.to_string())?;
        let chains = serde_json::to_value(&map.chains).unwrap_or_else(|_| json!([]));
        tx.execute(
            "INSERT INTO mt_maps (
                project, id, title, owner_nick, owner_host, state, shared, layout, direction,
                root, node_count, open_nodes, created_at, updated_at, chains
            ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)
            ON CONFLICT (project, id) DO UPDATE SET
                title = EXCLUDED.title,
                owner_nick = EXCLUDED.owner_nick,
                owner_host = EXCLUDED.owner_host,
                state = EXCLUDED.state,
                shared = EXCLUDED.shared,
                layout = EXCLUDED.layout,
                direction = EXCLUDED.direction,
                root = EXCLUDED.root,
                node_count = EXCLUDED.node_count,
                open_nodes = EXCLUDED.open_nodes,
                created_at = EXCLUDED.created_at,
                updated_at = EXCLUDED.updated_at,
                chains = EXCLUDED.chains",
            &[
                &project,
                &map.summary.id,
                &map.summary.title,
                &map.summary.owner_nick,
                &map.summary.owner_host,
                &map.summary.state,
                &map.summary.shared,
                &map.summary.layout,
                &map.summary.direction,
                &map.root,
                &map.summary.nodes,
                &map.summary.open_nodes,
                &map.summary.created_at,
                &map.summary.updated_at,
                &chains,
            ],
        )
        .map_err(|e| e.to_string())?;

        tx.execute("DELETE FROM mt_map_nodes WHERE project = $1 AND map_id = $2", &[&project, &map.summary.id])
            .map_err(|e| e.to_string())?;
        for (i, n) in map.nodes.iter().enumerate() {
            let ord = i as i32;
            let refs = serde_json::to_value(&n.refs).unwrap_or_else(|_| json!([]));
            tx.execute(
                "INSERT INTO mt_map_nodes (project, map_id, id, parent_id, kind, text, state, ord, refs, author, member)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
                &[&project, &map.summary.id, &n.id, &n.parent, &n.kind, &n.text, &n.state, &ord, &refs, &n.author, &n.member],
            )
            .map_err(|e| e.to_string())?;
        }

        tx.execute("DELETE FROM mt_map_edges WHERE project = $1 AND map_id = $2", &[&project, &map.summary.id])
            .map_err(|e| e.to_string())?;
        for ed in &map.edges {
            let refs = serde_json::to_value(&ed.refs).unwrap_or_else(|_| json!([]));
            tx.execute(
                "INSERT INTO mt_map_edges (project, map_id, id, from_node, to_node, label, refs)
                 VALUES ($1,$2,$3,$4,$5,$6,$7)",
                &[&project, &map.summary.id, &ed.id, &ed.from, &ed.to, &ed.label, &refs],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    fn get_map(&mut self, project: &str, id: i64) -> Result<Option<FullMap>, String> {
        let c = self.client()?;
        let rows = c
            .query(
                "SELECT id, title, owner_nick, owner_host, state, shared, layout, direction, root, node_count, open_nodes, created_at, updated_at, chains
                 FROM mt_maps WHERE project = $1 AND id = $2",
                &[&project, &id],
            )
            .map_err(|e| e.to_string())?;
        let Some(r) = rows.first() else { return Ok(None) };
        let chains_val: Value = r.get(13);
        let chains: Vec<FullChain> = serde_json::from_value(chains_val).unwrap_or_default();
        let node_rows = c
            .query(
                "SELECT id, parent_id, kind, text, state, refs, author, member FROM mt_map_nodes WHERE project = $1 AND map_id = $2 ORDER BY ord ASC",
                &[&project, &id],
            )
            .map_err(|e| e.to_string())?;
        let nodes = node_rows
            .into_iter()
            .map(|nr| {
                let refs_val: Value = nr.get(5);
                FullMapNode {
                    id: nr.get(0),
                    parent: nr.get(1),
                    kind: nr.get(2),
                    text: nr.get(3),
                    state: nr.get(4),
                    refs: serde_json::from_value(refs_val).unwrap_or_default(),
                    author: nr.get(6),
                    member: nr.get(7),
                }
            })
            .collect();
        let edge_rows = c
            .query(
                "SELECT id, from_node, to_node, label, refs FROM mt_map_edges WHERE project = $1 AND map_id = $2 ORDER BY id ASC",
                &[&project, &id],
            )
            .map_err(|e| e.to_string())?;
        let edges = edge_rows
            .into_iter()
            .map(|er| {
                let refs_val: Value = er.get(4);
                FullMapEdge {
                    id: er.get(0),
                    from: er.get(1),
                    to: er.get(2),
                    label: er.get(3),
                    refs: serde_json::from_value(refs_val).unwrap_or_default(),
                }
            })
            .collect();
        Ok(Some(FullMap {
            summary: FullMapSummary {
                id: r.get(0),
                title: r.get(1),
                owner_nick: r.get(2),
                owner_host: r.get(3),
                state: r.get(4),
                shared: r.get(5),
                layout: r.get(6),
                direction: r.get(7),
                nodes: r.get(9),
                open_nodes: r.get(10),
                created_at: r.get(11),
                updated_at: r.get(12),
            },
            root: r.get(8),
            nodes,
            edges,
            chains,
            links: Vec::new(),
        }))
    }

    fn all_maps(&mut self, project: &str) -> Result<Vec<FullMap>, String> {
        let ids: Vec<i64> = self
            .client()?
            .query("SELECT id FROM mt_maps WHERE project = $1 ORDER BY id ASC", &[&project])
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|r| r.get(0))
            .collect();
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(m) = self.get_map(project, id)? {
                out.push(m);
            }
        }
        Ok(out)
    }

    fn set_node_member(&mut self, project: &str, node_id: i64, member: &str) -> Result<bool, String> {
        let changed = self
            .client()?
            .execute(
                "UPDATE mt_map_nodes SET member = $3 WHERE project = $1 AND id = $2 AND member IS NULL",
                &[&project, &node_id, &member],
            )
            .map_err(|e| e.to_string())?;
        Ok(changed > 0)
    }

    fn put_cross_link(&mut self, project: &str, link: &CrossLink) -> Result<i64, String> {
        let existing = self
            .client()?
            .query(
                "SELECT id FROM mt_map_xlinks WHERE project = $1 AND from_node = $2 AND to_node = $3 AND label = $4",
                &[&project, &link.from_node, &link.to_node, &link.label],
            )
            .map_err(|e| e.to_string())?;
        if let Some(r) = existing.first() {
            return Ok(r.get(0));
        }
        let next = self.next_id(project, CounterKind::CrossLink)?;
        self.client()?
            .execute(
                "INSERT INTO mt_map_xlinks (project, id, from_map, from_node, to_map, to_node, label)
                 VALUES ($1,$2,$3,$4,$5,$6,$7)",
                &[&project, &next, &link.from_map, &link.from_node, &link.to_map, &link.to_node, &link.label],
            )
            .map_err(|e| e.to_string())?;
        Ok(next)
    }

    fn cross_links_of_map(&mut self, project: &str, map_id: i64) -> Result<Vec<CrossLink>, String> {
        let rows = self
            .client()?
            .query(
                "SELECT from_map, from_node, to_map, to_node, label
                 FROM mt_map_xlinks WHERE project = $1 AND (from_map = $2 OR to_map = $2) ORDER BY id ASC",
                &[&project, &map_id],
            )
            .map_err(|e| e.to_string())?;
        Ok(rows
            .into_iter()
            .map(|r| CrossLink {
                from_map: r.get(0),
                from_node: r.get(1),
                to_map: r.get(2),
                to_node: r.get(3),
                label: r.get(4),
            })
            .collect())
    }

    fn retire_project(&mut self, project: &str, why: &str) -> Result<Option<String>, String> {
        if !self.has_project(project)? {
            return Ok(None);
        }
        let retired = format!("{project}#{why}-{}", harness_journal::now_secs());
        let c = self.client()?;
        let mut tx = c.transaction().map_err(|e| e.to_string())?;
        for table in [
            "mt_projects",
            "mt_entries",
            "mt_entry_tags",
            "mt_entry_flags",
            "mt_entry_proofs",
            "mt_entry_links",
            "mt_entry_subjects",
            "mt_maps",
            "mt_map_nodes",
            "mt_map_edges",
            "mt_map_xlinks",
        ] {
            tx.execute(&format!("UPDATE {table} SET project = $2 WHERE project = $1"), &[&project, &retired])
                .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(Some(retired))
    }
}

fn main() -> std::process::ExitCode {
    harness_journal::run_backend(PostgresBackend::new())
}
