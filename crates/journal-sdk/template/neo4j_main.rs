//! Neo4j 5 property-graph + Lucene BM25 storage adapter for multitool journal, mind maps and
//! flowcharts (CON-231, IF-28).
//!
//! Stores entries, flags, subjects, mind maps, flowcharts, and cross-map links as a native
//! Neo4j 5 property graph (`:Project`, `:Entry`, `:Flag`, `:Subject`, `:Map`, `:MapNode` and
//! typed relationships `:HAS_FLAG`, `:ENTRY_LINK`, `:MENTIONS`, `:HAS_NODE`, `:PARENT_OF`,
//! `:FLOW_EDGE`, `:REFS_ENTRY`, `:CROSS_LINK`) over Neo4j 5's transactional HTTP Cypher API
//! (`/db/<database>/tx/commit`), using Neo4j 5's built-in Lucene BM25 fulltext index (`mt_entry_ft`)
//! with zero bundled or downloaded embedding models (CON-119, CON-227).

use base64::Engine as _;
use harness_journal::{
    AdapterConfig, CounterKind, CrossLink, FullChain, FullFlagState, FullMap, FullMapEdge,
    FullMapNode, FullMapSummary, StorageBackend, StoredEntry, lucene_or_query, score_text_lexical,
};
use serde_json::{Value, json};

struct Neo4jBackend {
    agent: ureq::Agent,
    endpoint: String,
    auth_header: Option<String>,
    last_cfg: Option<AdapterConfig>,
}

impl Neo4jBackend {
    fn new() -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        Neo4jBackend {
            agent,
            endpoint: String::new(),
            auth_header: None,
            last_cfg: None,
        }
    }

    /// Executes one or more Cypher statements in an implicit committed transaction and returns
    /// the `data` rows (each `row` array) of the last statement.
    fn cypher_batch(&self, statements: Vec<(&str, Value)>) -> Result<Vec<Vec<Value>>, String> {
        let stmts: Vec<Value> = statements
            .into_iter()
            .map(|(statement, parameters)| json!({"statement": statement, "parameters": parameters}))
            .collect();
        let body = json!({"statements": stmts}).to_string();
        let mut req = self
            .agent
            .post(&self.endpoint)
            .header("content-type", "application/json")
            .header("accept", "application/json;charset=UTF-8");
        if let Some(auth) = &self.auth_header {
            req = req.header("authorization", auth);
        }
        let mut resp = req
            .send(&body)
            .map_err(|e| format!("connecting to Neo4j at {}: {e}", self.endpoint))?;
        let status = resp.status().as_u16();
        let payload: Value = resp
            .body_mut()
            .read_json()
            .map_err(|e| format!("Neo4j HTTP {status} invalid JSON: {e}"))?;
        if let Some(errs) = payload["errors"].as_array().filter(|a| !a.is_empty()) {
            let msg = errs
                .iter()
                .map(|er| {
                    format!(
                        "{}: {}",
                        er["code"].as_str().unwrap_or("Neo4jError"),
                        er["message"].as_str().unwrap_or("unknown error")
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            return Err(msg);
        }
        if status >= 400 {
            return Err(format!("Neo4j HTTP {status}: {payload}"));
        }
        let rows = payload["results"]
            .as_array()
            .and_then(|res| res.last())
            .and_then(|last| last["data"].as_array())
            .map(|data| {
                data.iter()
                    .map(|d| d["row"].as_array().cloned().unwrap_or_default())
                    .collect()
            })
            .unwrap_or_default();
        Ok(rows)
    }

    fn cypher(&self, statement: &str, parameters: Value) -> Result<Vec<Vec<Value>>, String> {
        self.cypher_batch(vec![(statement, parameters)])
    }

    fn init_schema(&self) -> Result<(), String> {
        let ddl = [
            "CREATE INDEX mt_proj_key IF NOT EXISTS FOR (p:Project) ON (p.key)",
            "CREATE INDEX mt_entry_proj_id IF NOT EXISTS FOR (e:Entry) ON (e.project, e.id)",
            "CREATE INDEX mt_flag_proj_eid IF NOT EXISTS FOR (f:Flag) ON (f.project, f.entry_id)",
            "CREATE INDEX mt_subj_proj_name IF NOT EXISTS FOR (s:Subject) ON (s.project, s.name)",
            "CREATE INDEX mt_map_proj_id IF NOT EXISTS FOR (m:Map) ON (m.project, m.id)",
            "CREATE INDEX mt_node_proj_id IF NOT EXISTS FOR (n:MapNode) ON (n.project, n.id)",
            "CREATE FULLTEXT INDEX mt_entry_ft IF NOT EXISTS FOR (e:Entry) ON EACH [e.body, e.tags_text, e.category, e.feature]",
        ];
        for stmt in ddl {
            self.cypher(stmt, json!({}))?;
        }
        let _ = self.cypher("CALL db.awaitIndexes(30)", json!({}));
        Ok(())
    }

    fn seq_prop(kind: CounterKind) -> &'static str {
        match kind {
            CounterKind::Entry => "entry_seq",
            CounterKind::Map => "map_seq",
            CounterKind::Node => "node_seq",
            CounterKind::Edge => "edge_seq",
            CounterKind::CrossLink => "xlink_seq",
        }
    }

    fn decode_stored_entry(node: &Value, flags_val: &Value) -> StoredEntry {
        let str_opt = |k: &str| node[k].as_str().map(str::to_string);
        let tags: Vec<String> = node["tags"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let proofs: Vec<String> = node["proofs"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let mut flags: Vec<FullFlagState> = flags_val
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter(|f| !f.is_null() && f["flag"].is_string())
                    .map(|f| FullFlagState {
                        flag: f["flag"].as_str().unwrap_or_default().to_string(),
                        open: f["open"].as_bool().unwrap_or(true),
                        set_at: f["set_at"].as_i64().unwrap_or(0),
                        closed_at: f["closed_at"].as_i64(),
                        closed_by: f["closed_by"].as_str().map(str::to_string),
                        resolution: f["resolution"].as_str().map(str::to_string),
                    })
                    .collect()
            })
            .unwrap_or_default();
        flags.sort_by(|a, b| a.flag.cmp(&b.flag));
        StoredEntry {
            id: node["id"].as_i64().unwrap_or(0),
            created_at: node["created_at"].as_i64().unwrap_or(0),
            category: node["category"].as_str().unwrap_or_default().to_string(),
            body: node["body"].as_str().unwrap_or_default().to_string(),
            sha256: node["sha256"].as_str().unwrap_or_default().to_string(),
            salience: node["salience"].as_str().unwrap_or("medium").to_string(),
            agent: str_opt("agent"),
            agent_id: str_opt("agent_id"),
            session_id: str_opt("session_id"),
            feature: str_opt("feature"),
            source_artifact: str_opt("source_artifact"),
            member: str_opt("member"),
            tags,
            flags,
            proofs,
        }
    }
}

impl StorageBackend for Neo4jBackend {
    fn connect(&mut self, config: &AdapterConfig) -> Result<(), String> {
        if self.last_cfg.as_ref() == Some(config) && !self.endpoint.is_empty() {
            return Ok(());
        }
        let base = config
            .url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("http://127.0.0.1:7474")
            .trim_end_matches('/');
        let base = if base.contains("://") {
            base.to_string()
        } else {
            format!("http://{base}")
        };
        let db = config
            .database
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("neo4j");
        self.endpoint = format!("{base}/db/{db}/tx/commit");
        let user = config
            .user
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("neo4j");
        self.auth_header = config.password.as_deref().filter(|s| !s.is_empty()).map(|pw| {
            let encoded = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pw}"));
            format!("Basic {encoded}")
        });
        self.init_schema()?;
        self.last_cfg = Some(config.clone());
        Ok(())
    }

    fn has_project(&mut self, project: &str) -> Result<bool, String> {
        let rows = self.cypher(
            "RETURN EXISTS { MATCH (:Entry {project: $p}) } OR EXISTS { MATCH (:Map {project: $p}) }",
            json!({"p": project}),
        )?;
        Ok(rows.first().and_then(|r| r.first()).and_then(Value::as_bool).unwrap_or(false))
    }

    fn version(&mut self, project: &str) -> Result<String, String> {
        let rows = self.cypher(
            "MATCH (p:Project {key: $p}) RETURN coalesce(p.rev, 0)",
            json!({"p": project}),
        )?;
        Ok(rows
            .first()
            .and_then(|r| r.first())
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .to_string())
    }

    fn bump_version(&mut self, project: &str) -> Result<(), String> {
        self.cypher(
            "MERGE (p:Project {key: $p}) SET p.rev = coalesce(p.rev, 0) + 1",
            json!({"p": project}),
        )?;
        Ok(())
    }

    fn next_id(&mut self, project: &str, kind: CounterKind) -> Result<i64, String> {
        let prop = Self::seq_prop(kind);
        let stmt = format!(
            "MERGE (p:Project {{key: $p}}) SET p.{prop} = coalesce(p.{prop}, 0) + 1 RETURN p.{prop}"
        );
        let rows = self.cypher(&stmt, json!({"p": project}))?;
        rows.first()
            .and_then(|r| r.first())
            .and_then(Value::as_i64)
            .ok_or_else(|| "Neo4j sequence returned no id".to_string())
    }

    fn ensure_min_id(&mut self, project: &str, kind: CounterKind, min_id: i64) -> Result<(), String> {
        let prop = Self::seq_prop(kind);
        let stmt = format!(
            "MERGE (p:Project {{key: $p}})
             SET p.{prop} = CASE WHEN coalesce(p.{prop}, 0) < $min THEN $min ELSE p.{prop} END"
        );
        self.cypher(&stmt, json!({"p": project, "min": min_id}))?;
        Ok(())
    }

    fn put_entry(&mut self, project: &str, entry: &StoredEntry) -> Result<(), String> {
        let flags: Vec<Value> = entry
            .flags
            .iter()
            .map(|f| {
                json!({
                    "flag": f.flag,
                    "open": f.open,
                    "set_at": f.set_at,
                    "closed_at": f.closed_at,
                    "closed_by": f.closed_by,
                    "resolution": f.resolution,
                })
            })
            .collect();
        let tags_text = entry.tags.join(" ");
        self.cypher_batch(vec![
            (
                "MERGE (p:Project {key: $p})
                 MERGE (e:Entry {project: $p, id: $id})
                 MERGE (p)-[:HAS_ENTRY]->(e)
                 SET e.created_at = $created_at,
                     e.category = $category,
                     e.body = $body,
                     e.sha256 = $sha256,
                     e.salience = $salience,
                     e.agent = $agent,
                     e.agent_id = $agent_id,
                     e.session_id = $session_id,
                     e.feature = $feature,
                     e.source_artifact = $source_artifact,
                     e.member = $member,
                     e.tags = $tags,
                     e.tags_text = $tags_text,
                     e.proofs = $proofs
                 WITH e
                 OPTIONAL MATCH (e)-[rf:HAS_FLAG]->(oldf:Flag)
                 DETACH DELETE oldf",
                json!({
                    "p": project,
                    "id": entry.id,
                    "created_at": entry.created_at,
                    "category": entry.category,
                    "body": entry.body,
                    "sha256": entry.sha256,
                    "salience": entry.salience,
                    "agent": entry.agent,
                    "agent_id": entry.agent_id,
                    "session_id": entry.session_id,
                    "feature": entry.feature,
                    "source_artifact": entry.source_artifact,
                    "member": entry.member,
                    "tags": entry.tags,
                    "tags_text": tags_text,
                    "proofs": entry.proofs,
                }),
            ),
            (
                "MATCH (e:Entry {project: $p, id: $id})
                 UNWIND $flags AS fl
                 CREATE (f:Flag {
                     project: $p,
                     entry_id: $id,
                     flag: fl.flag,
                     open: fl.open,
                     set_at: fl.set_at,
                     closed_at: fl.closed_at,
                     closed_by: fl.closed_by,
                     resolution: fl.resolution
                 })
                 CREATE (e)-[:HAS_FLAG]->(f)",
                json!({
                    "p": project,
                    "id": entry.id,
                    "flags": flags,
                }),
            ),
        ])?;
        Ok(())
    }

    fn get_entry(&mut self, project: &str, id: i64) -> Result<Option<StoredEntry>, String> {
        let rows = self.cypher(
            "MATCH (e:Entry {project: $p, id: $id})
             OPTIONAL MATCH (e)-[:HAS_FLAG]->(f:Flag)
             RETURN properties(e), collect(properties(f))",
            json!({"p": project, "id": id}),
        )?;
        Ok(rows.first().map(|r| Self::decode_stored_entry(&r[0], &r[1])))
    }

    fn all_entries(&mut self, project: &str) -> Result<Vec<StoredEntry>, String> {
        let rows = self.cypher(
            "MATCH (e:Entry {project: $p})
             OPTIONAL MATCH (e)-[:HAS_FLAG]->(f:Flag)
             WITH e, collect(properties(f)) AS fl
             ORDER BY e.created_at DESC, e.id DESC
             RETURN properties(e) AS ep, fl",
            json!({"p": project}),
        )?;
        Ok(rows.iter().map(|r| Self::decode_stored_entry(&r[0], &r[1])).collect())
    }

    fn find_dedup(&mut self, project: &str, sha256: &str, category: &str, since_secs: i64) -> Result<Option<i64>, String> {
        let rows = self.cypher(
            "MATCH (e:Entry {project: $p, sha256: $sha, category: $cat})
             WHERE e.created_at >= $since
             RETURN e.id ORDER BY e.id DESC LIMIT 1",
            json!({"p": project, "sha": sha256, "cat": category, "since": since_secs}),
        )?;
        Ok(rows.first().and_then(|r| r.first()).and_then(Value::as_i64))
    }

    fn put_link(&mut self, project: &str, from_id: i64, to_id: i64, kind: &str) -> Result<bool, String> {
        let rows = self.cypher(
            "MATCH (a:Entry {project: $p, id: $from}), (b:Entry {project: $p, id: $to})
             OPTIONAL MATCH (a)-[existing:ENTRY_LINK {project: $p, kind: $kind}]->(b)
             WITH a, b, existing, existing IS NULL AS fresh
             MERGE (a)-[:ENTRY_LINK {project: $p, kind: $kind}]->(b)
             RETURN fresh",
            json!({"p": project, "from": from_id, "to": to_id, "kind": kind}),
        )?;
        Ok(rows.first().and_then(|r| r.first()).and_then(Value::as_bool).unwrap_or(false))
    }

    fn remove_link(&mut self, project: &str, from_id: i64, to_id: i64, kind: &str) -> Result<bool, String> {
        let rows = self.cypher(
            "MATCH (a:Entry {project: $p, id: $from})-[r:ENTRY_LINK {project: $p, kind: $kind}]->(b:Entry {project: $p, id: $to})
             DELETE r RETURN count(r) > 0",
            json!({"p": project, "from": from_id, "to": to_id, "kind": kind}),
        )?;
        Ok(rows.first().and_then(|r| r.first()).and_then(Value::as_bool).unwrap_or(false))
    }

    fn links_of(&mut self, project: &str, id: i64) -> Result<Vec<(String, String, i64)>, String> {
        let out_rows = self.cypher(
            "MATCH (a:Entry {project: $p, id: $id})-[r:ENTRY_LINK {project: $p}]->(b:Entry {project: $p})
             RETURN r.kind, b.id",
            json!({"p": project, "id": id}),
        )?;
        let in_rows = self.cypher(
            "MATCH (a:Entry {project: $p})-[r:ENTRY_LINK {project: $p}]->(b:Entry {project: $p, id: $id})
             RETURN r.kind, a.id",
            json!({"p": project, "id": id}),
        )?;
        let mut links = Vec::with_capacity(out_rows.len() + in_rows.len());
        for r in out_rows {
            if let (Some(k), Some(other)) = (r[0].as_str(), r[1].as_i64()) {
                links.push((k.to_string(), "out".into(), other));
            }
        }
        for r in in_rows {
            if let (Some(k), Some(other)) = (r[0].as_str(), r[1].as_i64()) {
                links.push((k.to_string(), "in".into(), other));
            }
        }
        Ok(links)
    }

    fn put_subjects(&mut self, project: &str, entry_id: i64, subs: &[(String, String)]) -> Result<(), String> {
        let items: Vec<Value> = subs.iter().map(|(s, k)| json!({"name": s, "kind": k})).collect();
        self.cypher_batch(vec![
            (
                "MATCH (e:Entry {project: $p, id: $id})-[r:MENTIONS]->() DELETE r",
                json!({"p": project, "id": entry_id}),
            ),
            (
                "MATCH (e:Entry {project: $p, id: $id})
                 UNWIND $items AS it
                 MERGE (s:Subject {project: $p, name: it.name})
                 MERGE (e)-[:MENTIONS {project: $p, kind: it.kind}]->(s)",
                json!({"p": project, "id": entry_id, "items": items}),
            ),
        ])?;
        Ok(())
    }

    fn subject_entries(&mut self, project: &str, subject: &str) -> Result<Vec<i64>, String> {
        let rows = self.cypher(
            "MATCH (e:Entry {project: $p})-[:MENTIONS]->(s:Subject {project: $p, name: $name})
             WITH DISTINCT e.id AS id
             ORDER BY id ASC
             RETURN id",
            json!({"p": project, "name": subject}),
        )?;
        Ok(rows.into_iter().filter_map(|r| r.first()?.as_i64()).collect())
    }

    fn entry_subjects(&mut self, project: &str, entry_id: i64) -> Result<Vec<String>, String> {
        let rows = self.cypher(
            "MATCH (e:Entry {project: $p, id: $id})-[:MENTIONS]->(s:Subject {project: $p})
             RETURN s.name",
            json!({"p": project, "id": entry_id}),
        )?;
        Ok(rows.into_iter().filter_map(|r| r.first()?.as_str().map(str::to_string)).collect())
    }

    fn entry_count(&mut self, project: &str) -> Result<usize, String> {
        let rows = self.cypher(
            "MATCH (e:Entry {project: $p}) RETURN count(e)",
            json!({"p": project}),
        )?;
        Ok(rows.first().and_then(|r| r.first()).and_then(Value::as_i64).unwrap_or(0).max(0) as usize)
    }

    fn search_lexical(&mut self, project: &str, query: &str, limit: usize) -> Result<Vec<(i64, f64)>, String> {
        let Some(lucene) = lucene_or_query(query) else {
            return Ok(Vec::new());
        };
        let lim = limit as i64;
        if let Ok(rows) = self.cypher(
            "CALL db.index.fulltext.queryNodes('mt_entry_ft', $q) YIELD node, score
             WHERE node.project = $p
             WITH node.id AS id, score
             ORDER BY score DESC, id DESC
             RETURN id, score
             LIMIT $lim",
            json!({"p": project, "q": lucene, "lim": lim}),
        ) && !rows.is_empty()
        {
            return Ok(rows
                .into_iter()
                .filter_map(|r| Some((r.first()?.as_i64()?, r.get(1)?.as_f64()?)))
                .collect());
        }
        // Fallback if Lucene analyzer strips short/symbol tokens.
        let all = self.all_entries(project)?;
        let mut hits: Vec<(i64, f64)> = all
            .into_iter()
            .filter_map(|e| {
                let s = score_text_lexical(query, &e.body, &e.category, &e.tags, e.feature.as_deref());
                (s > 0.0).then_some((e.id, s))
            })
            .collect();
        hits.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(b.0.cmp(&a.0)));
        hits.truncate(limit);
        Ok(hits)
    }

    fn put_map(&mut self, project: &str, map: &FullMap) -> Result<(), String> {
        let chains_json = serde_json::to_string(&map.chains).unwrap_or_else(|_| "[]".into());
        let nodes_json: Vec<Value> = map
            .nodes
            .iter()
            .enumerate()
            .map(|(ord, n)| {
                json!({
                    "id": n.id,
                    "parent_id": n.parent,
                    "kind": n.kind,
                    "text": n.text,
                    "state": n.state,
                    "ord": ord as i64,
                    "refs": n.refs,
                    "author": n.author,
                    "member": n.member,
                })
            })
            .collect();
        let edges_json: Vec<Value> = map
            .edges
            .iter()
            .map(|e| {
                json!({
                    "id": e.id,
                    "from": e.from,
                    "to": e.to,
                    "label": e.label,
                    "refs": e.refs,
                })
            })
            .collect();
        self.cypher_batch(vec![
            (
                "MERGE (p:Project {key: $p})
                 MERGE (m:Map {project: $p, id: $id})
                 MERGE (p)-[:HAS_MAP]->(m)
                 SET m.title = $title,
                     m.owner_nick = $owner_nick,
                     m.owner_host = $owner_host,
                     m.state = $state,
                     m.shared = $shared,
                     m.layout = $layout,
                     m.direction = $direction,
                     m.root = $root,
                     m.node_count = $node_count,
                     m.open_nodes = $open_nodes,
                     m.created_at = $created_at,
                     m.updated_at = $updated_at,
                     m.chains_json = $chains_json
                 WITH m
                 OPTIONAL MATCH (m)-[:HAS_NODE]->(oldn:MapNode)
                 OPTIONAL MATCH (oldn)-[fe:FLOW_EDGE]->()
                 OPTIONAL MATCH (oldn)-[pe:PARENT_OF]->()
                 OPTIONAL MATCH ()-[pe2:PARENT_OF]->(oldn)
                 OPTIONAL MATCH (oldn)-[re:REFS_ENTRY]->()
                 DELETE fe, pe, pe2, re",
                json!({
                    "p": project,
                    "id": map.summary.id,
                    "title": map.summary.title,
                    "owner_nick": map.summary.owner_nick,
                    "owner_host": map.summary.owner_host,
                    "state": map.summary.state,
                    "shared": map.summary.shared,
                    "layout": map.summary.layout,
                    "direction": map.summary.direction,
                    "root": map.root,
                    "node_count": map.summary.nodes,
                    "open_nodes": map.summary.open_nodes,
                    "created_at": map.summary.created_at,
                    "updated_at": map.summary.updated_at,
                    "chains_json": chains_json,
                }),
            ),
            (
                "MATCH (m:Map {project: $p, id: $map_id})-[:HAS_NODE]->(n:MapNode)
                 WHERE NOT n.id IN $keep_ids
                 DETACH DELETE n",
                json!({
                    "p": project,
                    "map_id": map.summary.id,
                    "keep_ids": map.nodes.iter().map(|n| n.id).collect::<Vec<_>>(),
                }),
            ),
            (
                "MATCH (m:Map {project: $p, id: $map_id})
                 UNWIND $nodes AS nd
                 MERGE (n:MapNode {project: $p, id: nd.id})
                 MERGE (m)-[:HAS_NODE]->(n)
                 SET n.map_id = $map_id,
                     n.parent_id = nd.parent_id,
                     n.kind = nd.kind,
                     n.text = nd.text,
                     n.state = nd.state,
                     n.ord = nd.ord,
                     n.refs = nd.refs,
                     n.author = nd.author,
                     n.member = nd.member",
                json!({
                    "p": project,
                    "map_id": map.summary.id,
                    "nodes": nodes_json,
                }),
            ),
            (
                "UNWIND $nodes AS nd
                 WITH nd WHERE nd.parent_id IS NOT NULL
                 MATCH (parent:MapNode {project: $p, id: nd.parent_id}), (child:MapNode {project: $p, id: nd.id})
                 MERGE (parent)-[:PARENT_OF]->(child)",
                json!({"p": project, "nodes": nodes_json}),
            ),
            (
                "UNWIND $nodes AS nd
                 UNWIND nd.refs AS eid
                 MATCH (n:MapNode {project: $p, id: nd.id}), (e:Entry {project: $p, id: eid})
                 MERGE (n)-[:REFS_ENTRY]->(e)",
                json!({"p": project, "nodes": nodes_json}),
            ),
            (
                "UNWIND $edges AS ed
                 MATCH (a:MapNode {project: $p, id: ed.from}), (b:MapNode {project: $p, id: ed.to})
                 CREATE (a)-[:FLOW_EDGE {project: $p, map_id: $map_id, id: ed.id, label: ed.label, refs: ed.refs}]->(b)",
                json!({"p": project, "map_id": map.summary.id, "edges": edges_json}),
            ),
        ])?;
        Ok(())
    }

    fn get_map(&mut self, project: &str, id: i64) -> Result<Option<FullMap>, String> {
        let map_rows = self.cypher(
            "MATCH (m:Map {project: $p, id: $id}) RETURN properties(m)",
            json!({"p": project, "id": id}),
        )?;
        let Some(mr) = map_rows.first().and_then(|r| r.first()) else {
            return Ok(None);
        };
        let chains: Vec<FullChain> = mr["chains_json"]
            .as_str()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        let node_rows = self.cypher(
            "MATCH (:Map {project: $p, id: $id})-[:HAS_NODE]->(n:MapNode)
             WITH n
             ORDER BY n.ord ASC
             RETURN properties(n)",
            json!({"p": project, "id": id}),
        )?;
        let nodes: Vec<FullMapNode> = node_rows
            .into_iter()
            .filter_map(|r| {
                let np = r.first()?;
                Some(FullMapNode {
                    id: np["id"].as_i64().unwrap_or(0),
                    parent: np["parent_id"].as_i64(),
                    kind: np["kind"].as_str().unwrap_or("note").to_string(),
                    text: np["text"].as_str().unwrap_or_default().to_string(),
                    state: np["state"].as_str().unwrap_or("open").to_string(),
                    refs: np["refs"]
                        .as_array()
                        .map(|a| a.iter().filter_map(Value::as_i64).collect())
                        .unwrap_or_default(),
                    author: np["author"].as_str().map(str::to_string),
                    member: np["member"].as_str().map(str::to_string),
                })
            })
            .collect();
        let edge_rows = self.cypher(
            "MATCH (a:MapNode {project: $p, map_id: $id})-[fe:FLOW_EDGE {project: $p, map_id: $id}]->(b:MapNode {project: $p, map_id: $id})
             RETURN fe.id, a.id, b.id, fe.label, fe.refs ORDER BY fe.id ASC",
            json!({"p": project, "id": id}),
        )?;
        let edges: Vec<FullMapEdge> = edge_rows
            .into_iter()
            .map(|r| FullMapEdge {
                id: r[0].as_i64().unwrap_or(0),
                from: r[1].as_i64().unwrap_or(0),
                to: r[2].as_i64().unwrap_or(0),
                label: r[3].as_str().unwrap_or_default().to_string(),
                refs: r[4]
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_i64).collect())
                    .unwrap_or_default(),
            })
            .collect();
        Ok(Some(FullMap {
            summary: FullMapSummary {
                id: mr["id"].as_i64().unwrap_or(id),
                title: mr["title"].as_str().unwrap_or_default().to_string(),
                owner_nick: mr["owner_nick"].as_str().unwrap_or_default().to_string(),
                owner_host: mr["owner_host"].as_str().map(str::to_string),
                state: mr["state"].as_str().unwrap_or("open").to_string(),
                shared: mr["shared"].as_bool().unwrap_or(true),
                layout: mr["layout"].as_str().unwrap_or("mindmap").to_string(),
                direction: mr["direction"].as_str().unwrap_or("right").to_string(),
                nodes: mr["node_count"].as_i64().unwrap_or(nodes.len() as i64),
                open_nodes: mr["open_nodes"].as_i64().unwrap_or(0),
                created_at: mr["created_at"].as_i64().unwrap_or(0),
                updated_at: mr["updated_at"].as_i64().unwrap_or(0),
            },
            root: mr["root"].as_i64().unwrap_or(0),
            nodes,
            edges,
            chains,
            links: Vec::new(),
        }))
    }

    fn all_maps(&mut self, project: &str) -> Result<Vec<FullMap>, String> {
        let rows = self.cypher(
            "MATCH (m:Map {project: $p}) RETURN m.id ORDER BY m.id ASC",
            json!({"p": project}),
        )?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            if let Some(id) = r.first().and_then(Value::as_i64)
                && let Some(m) = self.get_map(project, id)?
            {
                out.push(m);
            }
        }
        Ok(out)
    }

    fn set_node_member(&mut self, project: &str, node_id: i64, member: &str) -> Result<bool, String> {
        let rows = self.cypher(
            "MATCH (n:MapNode {project: $p, id: $id})
             WHERE n.member IS NULL
             SET n.member = $member
             RETURN count(n) > 0",
            json!({"p": project, "id": node_id, "member": member}),
        )?;
        Ok(rows.first().and_then(|r| r.first()).and_then(Value::as_bool).unwrap_or(false))
    }

    fn put_cross_link(&mut self, project: &str, link: &CrossLink) -> Result<i64, String> {
        let existing = self.cypher(
            "MATCH (a:MapNode {project: $p, id: $from})-[xl:CROSS_LINK {project: $p, label: $label}]->(b:MapNode {project: $p, id: $to})
             RETURN xl.id LIMIT 1",
            json!({"p": project, "from": link.from_node, "to": link.to_node, "label": link.label}),
        )?;
        if let Some(id) = existing.first().and_then(|r| r.first()).and_then(Value::as_i64) {
            return Ok(id);
        }
        let next = self.next_id(project, CounterKind::CrossLink)?;
        self.cypher(
            "MATCH (a:MapNode {project: $p, id: $from}), (b:MapNode {project: $p, id: $to})
             CREATE (a)-[:CROSS_LINK {project: $p, id: $id, from_map: $fmap, to_map: $tmap, label: $label}]->(b)",
            json!({
                "p": project,
                "id": next,
                "from": link.from_node,
                "to": link.to_node,
                "fmap": link.from_map,
                "tmap": link.to_map,
                "label": link.label,
            }),
        )?;
        Ok(next)
    }

    fn cross_links_of_map(&mut self, project: &str, map_id: i64) -> Result<Vec<CrossLink>, String> {
        let rows = self.cypher(
            "MATCH (a:MapNode {project: $p})-[xl:CROSS_LINK {project: $p}]->(b:MapNode {project: $p})
             WHERE xl.from_map = $map_id OR xl.to_map = $map_id
             WITH xl, a, b
             ORDER BY xl.id ASC
             RETURN xl.from_map, a.id, xl.to_map, b.id, xl.label",
            json!({"p": project, "map_id": map_id}),
        )?;
        Ok(rows
            .into_iter()
            .map(|r| CrossLink {
                from_map: r[0].as_i64().unwrap_or(0),
                from_node: r[1].as_i64().unwrap_or(0),
                to_map: r[2].as_i64().unwrap_or(0),
                to_node: r[3].as_i64().unwrap_or(0),
                label: r[4].as_str().unwrap_or_default().to_string(),
            })
            .collect())
    }

    fn retire_project(&mut self, project: &str, why: &str) -> Result<Option<String>, String> {
        if !self.has_project(project)? {
            return Ok(None);
        }
        let retired = format!("{project}#{why}-{}", harness_journal::now_secs());
        self.cypher_batch(vec![
            ("MATCH (p:Project {key: $old}) SET p.key = $new", json!({"old": project, "new": retired})),
            ("MATCH (n {project: $old}) SET n.project = $new", json!({"old": project, "new": retired})),
            ("MATCH ()-[r {project: $old}]-() SET r.project = $new", json!({"old": project, "new": retired})),
        ])?;
        Ok(Some(retired))
    }
}

fn main() -> std::process::ExitCode {
    harness_journal::run_backend(Neo4jBackend::new())
}
