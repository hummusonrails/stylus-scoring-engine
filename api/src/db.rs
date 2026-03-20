use rusqlite::{Connection, params};
use shared::{Rule, Direction};
use std::sync::Mutex;

#[derive(Debug, Clone, serde::Serialize)]
pub struct Experiment {
    pub id: i64,
    pub metric: f64,
    pub prev_metric: f64,
    pub status: String,
    pub description: String,
    pub timestamp: i64,
}

pub struct Db {
    conn: Mutex<Connection>,
}

impl Db {
    pub fn new(path: &str) -> Self {
        let conn = Connection::open(path).expect("failed to open db");
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS rules (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                factor_name TEXT NOT NULL,
                weight INTEGER NOT NULL,
                threshold INTEGER NOT NULL,
                direction TEXT NOT NULL,
                penalty_or_bonus INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS experiments (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                metric REAL NOT NULL,
                prev_metric REAL NOT NULL,
                status TEXT NOT NULL,
                description TEXT NOT NULL,
                timestamp INTEGER NOT NULL
            );"
        ).expect("failed to create tables");
        Self { conn: Mutex::new(conn) }
    }

    pub fn insert_rule(&self, rule: &Rule) -> rusqlite::Result<i64> {
        let conn = self.conn.lock().unwrap();
        let dir = match rule.direction {
            Direction::Above => "above",
            Direction::Below => "below",
        };
        conn.execute(
            "INSERT INTO rules (factor_name, weight, threshold, direction, penalty_or_bonus) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![rule.factor_name, rule.weight, rule.threshold, dir, rule.penalty_or_bonus],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_rules(&self) -> rusqlite::Result<Vec<Rule>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT factor_name, weight, threshold, direction, penalty_or_bonus FROM rules")?;
        let rules = stmt.query_map([], |row| {
            let dir_str: String = row.get(3)?;
            let direction = match dir_str.as_str() {
                "above" => Direction::Above,
                _ => Direction::Below,
            };
            Ok(Rule {
                factor_name: row.get(0)?,
                weight: row.get(1)?,
                threshold: row.get(2)?,
                direction,
                penalty_or_bonus: row.get(4)?,
            })
        })?.collect::<Result<Vec<_>, _>>()?;
        Ok(rules)
    }

    pub fn insert_experiment(&self, metric: f64, prev_metric: f64, status: &str, description: &str) -> rusqlite::Result<i64> {
        let conn = self.conn.lock().unwrap();
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        conn.execute(
            "INSERT INTO experiments (metric, prev_metric, status, description, timestamp) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![metric, prev_metric, status, description, ts],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_experiments(&self) -> rusqlite::Result<Vec<Experiment>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, metric, prev_metric, status, description, timestamp FROM experiments ORDER BY id ASC"
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Experiment {
                id: row.get(0)?,
                metric: row.get(1)?,
                prev_metric: row.get(2)?,
                status: row.get(3)?,
                description: row.get(4)?,
                timestamp: row.get(5)?,
            })
        })?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn replace_rules(&self, rules: &[Rule]) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM rules", [])?;
        for rule in rules {
            let dir = match rule.direction {
                Direction::Above => "above",
                Direction::Below => "below",
            };
            conn.execute(
                "INSERT INTO rules (factor_name, weight, threshold, direction, penalty_or_bonus) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![rule.factor_name, rule.weight, rule.threshold, dir, rule.penalty_or_bonus],
            )?;
        }
        Ok(())
    }
}
