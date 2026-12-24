use super::*;
use rusqlite::Connection;
use std::sync::{Arc, Barrier};
#[test]
fn seed_idempotent() {
    let mut db = Connection::open_in_memory().unwrap();
    for _ in 0..2 {
        store::init(&mut db).unwrap();
    }
    let all = store::jobs(&db).unwrap();
    assert_eq!(all.len(), 41);
    assert_eq!(all.iter().filter(|j| j.status == "done").count(), 41);
    assert_eq!(all.iter().filter(|j| j.status == "seen").count(), 0);
    assert_eq!(all.iter().filter(|j| j.company == "АО «Финтех»").count(), 3);
    assert_eq!(all.iter().filter(|j| j.company == "Banco Plata").count(), 2);
    assert!(all
        .iter()
        .all(|j| !j.description.is_empty() && j.url.starts_with("https://")));
}
#[test]
fn identity() {
    let key = |s: &str, t: &str| store::identity(s, t).unwrap();
    assert_eq!(
        key("https://x.ru/job/3/?utm_medium=a#x", "a"),
        key("https://www.x.ru/job/3", "b")
    );
    assert_ne!(
        key("https://x.ru/jobs?id=1", ""),
        key("https://x.ru/jobs?id=2", "")
    );
    let url =
        "https://www.tbank.ru/career/it/vacancy/kaluga/sa/ca55f0ed-d75c-437f-bd36-d0f34ac4cb88/";
    assert_eq!(key(url, ""), key(&url.replace("kaluga", "moskva"), ""));
    assert_ne!(
        key("https://fintech.ru/karera", "аналитик A"),
        key("https://fintech.ru/karera", "аналитик B")
    );
}
#[test]
fn only_one_last_request() {
    let path = std::env::temp_dir().join(format!("vm-test-{}.sqlite", std::process::id()));
    let mut db = Connection::open(&path).unwrap();
    store::init(&mut db).unwrap();
    for _ in 0..319 {
        assert!(store::reserve(&db, "2026-12", 320).unwrap());
    }
    let start = Arc::new(Barrier::new(2));
    let threads: Vec<_> = (0..2)
        .map(|_| {
            let p = path.clone();
            let barrier = start.clone();
            std::thread::spawn(move || {
                let c = Connection::open(p).unwrap();
                barrier.wait();
                store::reserve(&c, "2026-12", 320).unwrap()
            })
        })
        .collect();
    assert_eq!(
        threads
            .into_iter()
            .map(|t| t.join().unwrap() as usize)
            .sum::<usize>(),
        1
    );
    assert_eq!(store::used(&db, "2026-12").unwrap(), 320);
    assert!(store::reserve(&db, "2027-01", 320).unwrap());
    drop(db);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn yandex_xml() {
    use base64::Engine;
    let wrap = |s: &str| {
        serde_json::json!({"rawData":base64::engine::general_purpose::STANDARD.encode(s)})
            .to_string()
    };
    let xml = r#"<yandexsearch><response><results><grouping><group><doc><url>https://newcompany.ru/jobs/8</url><title>Системный <hlword>аналитик</hlword></title><passages><passage>API и SQL</passage></passages></doc></group></grouping></results></response></yandexsearch>"#;
    let rows = search::decode(&wrap(xml)).unwrap();
    assert_eq!(rows[0].title, "Системный аналитик");
    assert_eq!(rows[0].snippet, "API и SQL");
    assert!(
        search::decode(&wrap("<response><error code='15'/></response>"))
            .unwrap()
            .is_empty()
    );
    for input in [
        "{}",
        "<html/>",
        &wrap("<yandexsearch><response><error code='31'/></response></yandexsearch>"),
        &wrap("<other/>"),
    ] {
        assert!(search::decode(input).is_err());
    }
}
#[test]
fn sources_and_roles() {
    for link in [
        "https://spb.hh.ru/vacancy/1",
        "https://www.sberbank.ru/jobs/5",
        "https://sbertech.ru/jobs/4",
        "https://127.0.0.1/x",
        "https://user@org.ru/vacancy/1",
        "https://career.habr.com/vacancies/4",
        "https://corp.com:9000/jobs",
        "https://rekru.ru/list",
        "javascript:alert(1)",
        "https://career.ru@localhost/",
    ] {
        assert!(filter::safe_url(link).is_none(), "{link}");
    }
    for title in [
        "System Analyst",
        "Senior Systems Analyst",
        "Ведущий системный аналитик",
        "Аналитик интеграций",
        "Бизнес-системный аналитик",
    ] {
        assert!(filter::role(title, ""), "{title}");
    }
    assert!(!filter::role(
        "Java-разработчик",
        "В команде работает системный аналитик. REST API, SQL, Kafka"
    ));
    assert!(!filter::role("Курс Системный аналитик", "REST API"));
    assert!(!filter::role("Продуктовый аналитик", "SQL"));
    assert!(filter::role(
        "Middle Business Analyst",
        "Разработка API и моделей данных, интеграции"
    ));
}
#[test]
fn real_job_evidence() {
    let h = search::Hit {
        url: "https://career.newbank.ru/jobs/54".into(),
        title: "Системный аналитик".into(),
        snippet: "Платежи".into(),
    };
    let html = r#"<html><script type="application/ld+json">{"@graph":[{"@type":"JobPosting","title":"Системный аналитик","hiringOrganization":{"name":"Новый Банк","sameAs":"https://newbank.ru/"},"description":"Проектирование API. Платежи. Kafka.","jobLocationType":"TELECOMMUTE"}]}</script></html>"#;
    let find = |s: &str| filter::extract(&h, s, &Default::default(), "2026-12-24");
    let jobs = find(html);
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].company, "Новый Банк");
    assert_eq!(jobs[0].mode, "Удалённо");
    assert_eq!(jobs[0].status, "new");
    assert_eq!(jobs[0].salary, "");
    assert!(find(&html.replace("Платежи", "Проект для Сбербанка")).is_empty());
    assert!(find(&html.replace("Платежи", "Вакансия в архиве")).is_empty());
    assert!(find(&html.replace("Платежи", "Вакансия закрыта")).is_empty());
    assert!(find(&html.replace("JobPosting", "Article")).is_empty());
    assert!(find(&html.replace(
        "jobLocationType",
        r#"validThrough":"2022-01-03","jobLocationType"#
    ))
    .is_empty());
    assert_ne!(
        find(&html.replace("https://newbank.ru", "https://somesite.ru"))[0].status,
        "new"
    );
}
#[test]
fn standard_html() {
    let h = search::Hit {
        url: "https://paygine.ru/vacancies/343".into(),
        title: "Карьера".into(),
        snippet: "".into(),
    };
    let html="<html><h1>Системный аналитик</h1><main>Что делать. Описание REST API. Требования к кандидату. Москва, работа удалённо. Доход от 280 000 ₽ на руки. Откликнуться.</main></html>";
    let results = filter::extract(&h, html, &Default::default(), "2026-12-24");
    assert_eq!(results.len(), 1);
    let j = &results[0];
    assert_eq!(j.company, "Paygine");
    assert_eq!(j.mode, "Удалённо");
    assert!(j.salary.contains("280 000"));
    assert!(j.tags.iter().any(|t| t.contains("260")));
    let gross = filter::extract(
        &h,
        &html.replace("на руки", "до вычета налогов"),
        &Default::default(),
        "2026-12-24",
    );
    assert!(gross[0].tags.iter().all(|t| !t.contains("260")));
    assert!(filter::extract(
        &h,
        "<html><title>404</title></html>",
        &Default::default(),
        "2026-12-24"
    )
    .is_empty());
}

#[test]
fn budget_no_key_partial_results_and_rerun() {
    let mut db = Connection::open_in_memory().unwrap();
    store::init(&mut db).unwrap();
    let mut cfg: Config = toml::from_str(DEFAULT_CONFIG).unwrap();
    assert!(cfg.check().is_ok());
    let month = now()[..7].to_string();
    let hit = search::Hit {
        url: "https://paygine.ru/vacancies/55555".into(),
        title: "Системный аналитик".into(),
        snippet: "REST".into(),
    };
    let page = |h: &search::Hit| {
        Ok((h.clone(),"<html><h1>Системный аналитик</h1><main>Требования к кандидату. Обязанности. Работа удалённо. REST.</main></html>".to_string()))
    };
    let no = scan(&db, &cfg, false, |_| panic!(), page).unwrap();
    assert!(!no.error.is_empty());
    assert_eq!(store::used(&db, &month).unwrap(), 0);
    cfg.monthly_limit = 3;
    let mut i = 0;
    let run = scan(
        &db,
        &cfg,
        true,
        |_| {
            i += 1;
            if i == 2 {
                anyhow::bail!("нет сети")
            };
            Ok(vec![hit.clone()])
        },
        page,
    )
    .unwrap();
    assert_eq!(run.succeeded, 1);
    assert_eq!(run.new, 1);
    assert_eq!(run.error, "нет сети");
    let run = scan(&db, &cfg, true, |_| Ok(vec![hit.clone()]), page).unwrap();
    assert_eq!(run.new, 0);
    assert_eq!(store::jobs(&db).unwrap().len(), 42);
    assert_eq!(store::used(&db, &month).unwrap(), 3);
    assert!(run.error.contains("лимит"));
    let run = scan(&db, &cfg, true, |_| panic!(), page).unwrap();
    assert_eq!(run.succeeded, 0);
    assert_eq!(store::used(&db, &month).unwrap(), 3);
}
#[test]
fn address_guard() {
    for s in [
        "127.0.0.1",
        "169.254.169.254",
        "10.0.0.1",
        "::1",
        "fc00::1",
        "::ffff:10.1.1.1",
    ] {
        assert!(!search::public_ip(s.parse().unwrap()));
    }
    assert!(search::public_ip("8.8.8.8".parse().unwrap()));
}
#[test]
fn static_report_escapes_external_input() {
    let mut db = Connection::open_in_memory().unwrap();
    store::init(&mut db).unwrap();
    let cfg: Config = toml::from_str(DEFAULT_CONFIG).unwrap();
    let j = store::Job {
        key: "fake".into(),
        title: "</script><img src=x onerror=alert(1)>".into(),
        status: "new".into(),
        url: "https://paygine.ru/vacancies/5".into(),
        ..Default::default()
    };
    store::insert(&db, &j, 1).unwrap();
    let s = render(&db, &cfg, false).unwrap();
    assert!(!s.contains("</script><img"));
    assert!(s.contains("Отработано"));
    assert!(!s.contains("__VM_DATA__"));
}
#[test]
#[ignore = "Set VM_SAMPLE_DIR to a local folder containing HTML from the three employers"]
fn employer_snapshots() {
    let folder = std::env::var("VM_SAMPLE_DIR").unwrap();
    for url in [
        "https://www.uzcard.uz/vacancy/lead_systems_analyst",
        "https://www.simbirsoft.com/vacancies/systems-analyst/",
        "https://magnit.tech/vacancies/3090",
    ] {
        let h = search::Hit {
            url: url.into(),
            title: "Системный аналитик".into(),
            snippet: String::new(),
        };
        let html =
            std::fs::read_to_string(format!("{folder}/{}.html", url.split('/').nth(2).unwrap()))
                .unwrap();
        let list = filter::extract(&h, &html, &Default::default(), "2026-12-24");
        println!(
            "{url} {:?}",
            list.iter().map(|j| (&j.title, &j.mode)).collect::<Vec<_>>()
        );
        assert_eq!(list.len(), 1, "{url}");
        assert_eq!(list[0].status, "new");
    }
}
#[test]
fn shared_page_cannot_hide_new_position() {
    let mut db = Connection::open_in_memory().unwrap();
    store::init(&mut db).unwrap();
    let mut cfg: Config = toml::from_str(DEFAULT_CONFIG).unwrap();
    cfg.queries.truncate(1);
    let h = Hit {
        url: "https://fintech.ru/karera".into(),
        title: "Системный аналитик · BPMN".into(),
        snippet: "удалённо от 280 000 ₽ на руки".into(),
    };
    let html="<h1>Карьера</h1><section><h2>Системный аналитик</h2><p>Обязанности. Работа над схемами BPMN и их моделирование.</p></section><section><h2>Системный аналитик</h2><p>Обязанности. Новый процессинг и переводы СБП. Работа только в офисе.</p></section><section><h2>Системный аналитик</h2><p>Обязанности. Разработка банковской системы для Сбера.</p></section>";
    for expected in [1, 0] {
        let r = scan(
            &db,
            &cfg,
            true,
            |_| Ok(vec![h.clone(), h.clone()]),
            |h| Ok((h.clone(), html.into())),
        )
        .unwrap();
        assert_eq!(r.pages, 1);
        assert_eq!(r.new, expected);
    }
    let all = store::jobs(&db).unwrap();
    let job = &all[0];
    assert_eq!(job.mode, "Офис");
    assert_eq!(job.salary, "");
    assert!(job.description.contains("Новый процессинг"));
}
#[test]
fn shared_json_distinct_vacancies() {
    let h = Hit {
        url: "https://paygine.ru/vacancies".into(),
        title: "Системный аналитик".into(),
        snippet: "Удаленно, от 280 000 ₽ на руки".into(),
    };
    let html = r#"<script type="application/ld+json">[{"@type":"JobPosting","title":"Системный аналитик","description":"Департамент архитектуры"},{"@type":"JobPosting","title":"Системный аналитик","description":"Платежи и API"},{"@type":"JobPosting","title":"Системный аналитик","description":"Проект Сбера"}]</script>"#;
    let j = filter::extract(&h, html, &Default::default(), "2026-12-24");
    assert_eq!(j.len(), 2);
    assert_ne!(j[0].key, j[1].key);
    assert_eq!(j[1].salary, "");
    assert_eq!(j[0].mode, "Уточнить");
}
#[test]
#[ignore = "Set VM_SAMPLE_DIR to a local folder containing employer listings"]
fn actual_catalogs() {
    let dir = std::env::var("VM_SAMPLE_DIR").unwrap();
    let mut db = Connection::open_in_memory().unwrap();
    store::init(&mut db).unwrap();
    let keys: HashSet<_> = store::jobs(&db)
        .unwrap()
        .into_iter()
        .map(|j| j.key)
        .collect();
    for (url, count) in [
        ("https://fintech.ru/karera", 3),
        ("https://st.by/en/career/vacancies/", 1),
    ] {
        let h = Hit {
            url: url.into(),
            title: "Вакансии".into(),
            snippet: "Системный аналитик".into(),
        };
        let html =
            fs::read_to_string(format!("{dir}/{}.html", url.split('/').nth(2).unwrap())).unwrap();
        let j = filter::extract(&h, &html, &Default::default(), "2026-12-24");
        println!("{url} {:?}", j.iter().map(|j| &j.key).collect::<Vec<_>>());
        assert_eq!(j.len(), count);
        for job in j {
            assert!(keys.contains(&job.key), "unmatched {}", job.key)
        }
    }
}
