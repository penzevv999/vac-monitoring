use anyhow::{ensure, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Default, Serialize, Deserialize, Clone, Debug)]
pub struct Job {
    pub key: String,
    pub company: String,
    pub title: String,
    pub url: String,
    pub mode: String,
    pub city: String,
    pub salary: String,
    pub description: String,
    pub note: String,
    pub first: String,
    pub status: String,
    pub sector: String,
    pub experience: String,
    pub tags: Vec<String>,
}

pub fn host(url: &Url) -> String {
    url.host_str()
        .unwrap_or_default()
        .trim_start_matches("www.")
        .to_lowercase()
}
pub fn identity(link: &str, title: &str) -> Result<String> {
    let u = Url::parse(link)?;
    ensure!(
        u.scheme() == "https" && u.host_str().is_some(),
        "Некорректная ссылка"
    );
    let host = host(&u);
    let path = u.path().trim_end_matches('/');
    if host == "tbank.ru" {
        let id = path.rsplit('/').next().unwrap_or("");
        if id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
            return Ok(format!("{host}/{id}"));
        }
    }
    let mut pairs: Vec<_> = u
        .query_pairs()
        .filter(|(k, _)| {
            let key = k.to_lowercase();
            !(key.starts_with("utm_")
                || matches!(
                    key.as_str(),
                    "yclid" | "gclid" | "fbclid" | "from" | "ref" | "referrer" | "source"
                )
                || (host == "rabota-vtb.ru" && key == "city"))
        })
        .collect();
    pairs.sort();
    let query = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish();
    let is_listing = matches!(
        path.rsplit('/').next().unwrap_or(""),
        "" | "karera"
            | "career"
            | "careers"
            | "vacancies"
            | "jobs"
            | "vacancy"
            | "job"
            | "vakansii"
            | "work"
    );
    let suffix = if is_listing && query.is_empty() {
        format!(
            "#{}",
            title
                .to_lowercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        )
    } else if !query.is_empty() {
        format!("?{query}")
    } else {
        String::new()
    };
    Ok(format!("{host}{path}{suffix}"))
}

pub fn init(db: &mut Connection) -> Result<()> {
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    let tx = db.transaction()?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS jobs(id INTEGER PRIMARY KEY, key TEXT UNIQUE NOT NULL, payload TEXT NOT NULL, batch INTEGER NOT NULL);
 CREATE TABLE IF NOT EXISTS usage(month TEXT PRIMARY KEY, attempts INTEGER NOT NULL);
 CREATE TABLE IF NOT EXISTS runs(id INTEGER PRIMARY KEY, report TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);")?;
    if tx.execute("INSERT OR IGNORE INTO meta VALUES('history-v1','1')", [])? > 0 {
        let mut rdr = csv::ReaderBuilder::new()
            .delimiter(b';')
            .from_reader(include_bytes!("../assets/history.csv").as_slice());
        for row in rdr.records() {
            let r = row?;
            ensure!(r.len() == 13, "Неполная строка истории");
            let job = Job {
                key: identity(&r[5], &r[4])?,
                company: r[3].into(),
                title: r[4].into(),
                url: r[5].into(),
                mode: r[6].into(),
                city: r[7].into(),
                experience: r[8].into(),
                sector: r[9].into(),
                description: r[11].into(),
                note: r[12].into(),
                first: r[0].into(),
                status: if &r[2] == "Отработано" {
                    "done"
                } else {
                    "seen"
                }
                .into(),
                ..Job::default()
            };
            ensure!(insert(&tx, &job, 0)?, "Повтор в начальной истории");
        }
    }
    tx.commit()?;
    Ok(())
}
pub fn insert(db: &Connection, j: &Job, batch: i64) -> Result<bool> {
    Ok(db.execute(
        "INSERT OR IGNORE INTO jobs(key,payload,batch) VALUES(?1,?2,?3)",
        params![j.key, serde_json::to_string(j)?, batch],
    )? == 1)
}
pub fn jobs(db: &Connection) -> Result<Vec<Job>> {
    let mut stmt = db.prepare("SELECT payload FROM jobs ORDER BY batch DESC, id")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect()
}
pub fn used(db: &Connection, month: &str) -> Result<u32> {
    Ok(db
        .query_row("SELECT attempts FROM usage WHERE month=?1", [month], |r| {
            r.get(0)
        })
        .optional()?
        .unwrap_or(0))
}
pub fn reserve(db: &Connection, month: &str, limit: u32) -> Result<bool> {
    if limit == 0 {
        return Ok(false);
    }
    // Commit each attempt before making a network request, even on failure.
    Ok(db.execute("INSERT INTO usage(month,attempts) VALUES(?1,1) ON CONFLICT(month) DO UPDATE SET attempts=attempts+1 WHERE attempts < ?2",params![month,limit.min(320)])?==1)
}
