mod filter;
mod search;
mod store;
#[cfg(test)]
mod tests;

use anyhow::{bail, ensure, Context, Result};
use chrono::{DateTime, Utc};
use fs2::FileExt;
use rusqlite::{params, Connection, OptionalExtension};
use search::Hit;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    env,
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    time::SystemTime,
};

const DEFAULT_CONFIG: &str = include_str!("../assets/config.toml");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    monthly_limit: u32,
    page_limit: usize,
    queries: Vec<String>,
    #[serde(default)]
    employers: filter::Employers,
}
impl Config {
    fn check(&self) -> Result<()> {
        ensure!(
            self.monthly_limit <= 320,
            "monthly_limit должен быть от 0 до 320"
        );
        ensure!(
            (1..=80).contains(&self.page_limit),
            "page_limit должен быть от 1 до 80"
        );
        ensure!(
            (1..=5).contains(&self.queries.len()),
            "Нужно от 1 до 5 поисковых запросов"
        );
        ensure!(
            self.queries
                .iter()
                .all(|q| !q.trim().is_empty() && q.chars().count() <= 400),
            "Длина каждого запроса от 1 до 400 символов"
        );
        for (h, n) in &self.employers {
            ensure!(
                filter::safe_url(&format!("https://{h}")).is_some_and(|u| store::host(&u) == *h)
                    && !n.trim().is_empty(),
                "Проверьте домен {h}. Используйте строчные буквы без www, пути и протокола"
            );
        }
        Ok(())
    }
}
fn now() -> String {
    let dt: DateTime<Utc> = SystemTime::now().into();
    (dt + chrono::Duration::hours(3))
        .format("%Y-%m-%d %H:%M")
        .to_string()
}

#[derive(Default, Serialize, Deserialize)]
struct Report {
    stamp: String,
    attempts: usize,
    succeeded: usize,
    found: usize,
    pages: usize,
    failed: usize,
    new: usize,
    review: usize,
    error: String,
    skipped: usize,
}

fn scan<Q, P>(db: &Connection, cfg: &Config, ready: bool, mut query: Q, page: P) -> Result<Report>
where
    Q: FnMut(&str) -> Result<Vec<Hit>>,
    P: Sync + Fn(&Hit) -> Result<(Hit, String)>,
{
    let mut report = Report {
        stamp: now(),
        ..Default::default()
    };
    let existing: HashSet<_> = store::jobs(db)?.into_iter().map(|j| j.key).collect();
    let mut seen = HashSet::new();
    let mut pending = Vec::new();
    if !ready {
        report.error = "Настройте идентификатор каталога и ключ Яндекса.".into()
    } else {
        for q in &cfg.queries {
            if !store::reserve(db, &now()[..7], cfg.monthly_limit)? {
                report.error = "Месячный лимит исчерпан. Дальнейшие запросы остановлены.".into();
                break;
            }
            report.attempts += 1;
            let hits = match query(q) {
                Ok(h) => h,
                Err(e) => {
                    report.error = format!("{e:#}");
                    break;
                }
            };
            report.succeeded += 1;
            report.found += hits.len();
            let mut batch = Vec::new();
            for h in hits {
                if !filter::candidate(&h) {
                    continue;
                }
                let Ok(k) = store::identity(&h.url, "") else {
                    continue;
                };
                if (k.ends_with("#") || !existing.contains(&k)) && seen.insert(k) {
                    batch.push(h)
                }
            }
            pending.push(batch)
        }
    }
    // Share the page budget across queries while retaining the search order per query.
    let mut work = vec![];
    let mut remaining = cfg.page_limit;
    for (i, batch) in pending.iter().enumerate() {
        let limit = remaining.div_ceil(pending.len() - i).min(batch.len());
        work.extend_from_slice(&batch[..limit]);
        remaining -= limit;
        report.skipped += batch.len() - limit;
    }
    let done = serde_json::to_string(&Report {
        stamp: report.stamp.clone(),
        error: "Проверка прервана до завершения.".into(),
        ..Default::default()
    })?;
    db.execute("INSERT INTO runs(report) VALUES(?1)", [done])?;
    let run = db.last_insert_rowid();
    for group in work.chunks(4) {
        let results = std::thread::scope(|s| {
            let workers: Vec<_> = group.iter().map(|h| s.spawn(|| page(h))).collect();
            workers
                .into_iter()
                .map(|h| {
                    h.join()
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("Ошибка обработки страницы")))
                })
                .collect::<Vec<_>>()
        });
        for res in results {
            let Ok((h, html)) = res else {
                report.failed += 1;
                continue;
            };
            report.pages += 1;
            for j in filter::extract(&h, &html, &cfg.employers, &report.stamp[..10]) {
                if store::insert(db, &j, run)? {
                    if j.status == "review" {
                        report.review += 1
                    } else {
                        report.new += 1
                    }
                }
            }
        }
    }
    if report.failed > 0 && report.pages == 0 && report.error.is_empty() {
        report.error =
            "Не удалось загрузить страницы работодателей. Проверьте сеть и доступность сайтов."
                .into()
    }
    db.execute(
        "UPDATE runs SET report=?1 WHERE id=?2",
        params![serde_json::to_string(&report)?, run],
    )?;
    Ok(report)
}

fn promote(db: &Connection, cfg: &Config) -> Result<()> {
    if cfg.employers.is_empty() {
        return Ok(());
    }
    for mut j in store::jobs(db)?
        .into_iter()
        .filter(|j| j.status == "review")
    {
        let Some(u) = filter::safe_url(&j.url) else {
            continue;
        };
        if let Some(company) = cfg.employers.get(&store::host(&u)) {
            j.company = company.clone();
            j.status = "new".into();
            j.note = "Домен подтверждён в настройках.".into();
            db.execute(
                "UPDATE jobs SET payload=?1 WHERE key=?2",
                params![serde_json::to_string(&j)?, j.key],
            )?;
        }
    }
    Ok(())
}

fn render(db: &Connection, cfg: &Config, ready: bool) -> Result<String> {
    let last: Option<String> = db
        .query_row(
            "SELECT report FROM runs ORDER BY id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let last = last
        .map(|s| serde_json::from_str::<Report>(&s))
        .transpose()?;
    let date = now();
    let mut jobs = store::jobs(db)?;
    for j in &mut jobs {
        if j.tags.is_empty() {
            j.tags = filter::tags(&format!("{} {}", j.title, j.description))
        }
        if j.status == "review" {
            j.url.clear()
        }
    }
    let data = serde_json::json!({"jobs":jobs,"last":last,"ready":ready,"date":date,"used":store::used(db,&date[..7])?,"limit":cfg.monthly_limit});
    let safe = data
        .to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026");
    Ok(include_str!("../assets/report.html").replacen("__VM_DATA__", &safe, 1))
}

fn atomic(path: &Path, text: &str) -> Result<()> {
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(tmp, path)?;
    Ok(())
}
fn home() -> Result<PathBuf> {
    if let Some(p) = env::var_os("VM_HOME") {
        return Ok(p.into());
    }
    Ok(PathBuf::from(env::var_os("HOME").context("Нет HOME")?)
        .join("Library/Application Support/VacancyMonitor"))
}
fn credentials(root: &Path) -> (String, String) {
    let val = |var: &str, name: &str| {
        env::var(var)
            .ok()
            .or_else(|| fs::read_to_string(root.join(name)).ok())
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    (
        val("YANDEX_FOLDER_ID", "folder-id"),
        val("YANDEX_API_KEY", "api-key"),
    )
}
fn valid(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && s.bytes().all(|c| c.is_ascii_graphic())
}
fn main() -> Result<()> {
    let cmd = env::args().nth(1).unwrap_or_else(|| "report".into());
    if !matches!(cmd.as_str(), "run" | "report" | "init" | "status") {
        println!("vacancy-monitor 0.1.0\n  init, report    локальный отчёт без сетевых запросов\n  run             проверка через Yandex Search API и запись отчёта\n  status          показать доступный лимит и состояние настройки");
        ensure!(
            matches!(cmd.as_str(), "help" | "-h" | "--help"),
            "Неизвестная команда"
        );
        return Ok(());
    }
    let dir = home()?;
    let fresh = !dir.exists();
    fs::create_dir_all(&dir)?;
    if fresh {
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?
    }
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(dir.join(".lock"))?;
    lock.try_lock_exclusive()
        .context("Уже выполняется другая проверка")?;
    let config = dir.join("config.toml");
    if !config.exists() {
        atomic(&config, DEFAULT_CONFIG)?
    }
    let cfg: Config =
        toml::from_str(&fs::read_to_string(&config)?).context("Проверьте config.toml")?;
    cfg.check()?;
    let mut db = Connection::open(dir.join("vacancies.db"))?;
    store::init(&mut db)?;
    promote(&db, &cfg)?;
    let (folder, key) = credentials(&dir);
    let ready = valid(&folder) && folder.len() <= 50 && valid(&key);
    let mut failed = false;
    if cmd == "run" {
        let result = scan(
            &db,
            &cfg,
            ready,
            |q| search::request(&folder, q, &key),
            search::page,
        )?;
        println!("Запросы с ответом Яндекса: {} из {}. Новых вакансий: {}. Проверить домены: {}. Недоступных страниц: {}.",result.succeeded,result.attempts,result.new,result.review,result.failed);
        if !result.error.is_empty() {
            eprintln!("{}", result.error);
            failed = true
        }
    }
    println!(
        "Доступ настроен: {}. Учтено попыток за месяц: {} из {}.",
        if ready { "да" } else { "нет" },
        store::used(&db, &now()[..7])?,
        cfg.monthly_limit
    );
    if cmd != "status" {
        let out = dir.join("report.html");
        atomic(&out, &render(&db, &cfg, ready)?)?;
        println!("Отчёт: {}", out.display());
    }
    if failed {
        bail!("Проверка завершилась с ошибкой. История сохранена.")
    }
    Ok(())
}
