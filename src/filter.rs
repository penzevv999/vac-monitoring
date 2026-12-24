use crate::{
    search::Hit,
    store::{host, identity, Job},
};
use regex::Regex;
use scraper::{Html, Selector};
use serde_json::Value;
use std::{collections::BTreeMap, sync::LazyLock};
use url::Url;
pub type Employers = BTreeMap<String, String>;
const BLOCK:&str="hh.ru hh.kz hh.uz hh.by hh.ua headhunter.ru rabota.by rabota.ru career.habr.com habr.com superjob.ru avito.ru zarplata.ru trudvsem.ru trud.com joblab.ru job.ru jobinmoscow.ru dreamjob.ru teamly.ru getmatch.ru careerspace.app geekjob.ru jobfilter.ru jobers.ru careerist.ru indeed.com linkedin.com telegram.me t.me vk.com ok.ru dzen.ru youtube.com vc.ru habr.ru glassdoor.com talent.com jooble.org gorodrabot.ru rabota1000.ru finder.vc joblum.com vaiti.tech podustal.ru workaem.com sobes.tech rekru.ru allworkscenter.com hirehi.ru notajob.pro rockethunt.ai remotive.com h.careers over-offer.ru nesiditsa.ru irfanmiral.com jobgether.com jobsora.com jobleads.com remote-job.ru grintern.ru careers.habr.com rabota.mail.ru youtu.be sber.ru sberbank.ru sbertech.ru sberdevices.ru sbermarket.ru sberbank.com sberbank.jobs rabota.sber.ru sbercloud.ru sberbank-ast.ru domclick.ru sberlogistics.ru";
pub fn safe_url(link: &str) -> Option<Url> {
    if link.len() > 2048 || link.chars().any(|c| c.is_control()) {
        return None;
    }
    let mut u = Url::parse(link.trim()).ok()?;
    if u.scheme() != "https"
        || u.port().is_some()
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return None;
    }
    let h = u.domain()?;
    if !h.contains('.')
        || h.ends_with('.')
        || h.ends_with(".local")
        || h.ends_with(".internal")
        || h.ends_with(".localhost")
        || h.split('.').any(|p| p.starts_with("sber"))
        || BLOCK
            .split_whitespace()
            .any(|b| h == b || h.ends_with(&format!(".{b}")))
    {
        return None;
    }
    let path = u.path().to_lowercase();
    if [
        "/blog/",
        "/article/",
        "/course/",
        "/resume/",
        "/news/",
        "/search/",
        "/salary/",
        "/resumes/",
    ]
    .iter()
    .any(|s| path.contains(s))
    {
        return None;
    }
    u.set_fragment(None);
    Some(u)
}
fn contains(s: &str, items: &[&str]) -> bool {
    items.iter().any(|x| s.contains(x))
}
fn lower(s: &str) -> String {
    s.to_lowercase()
        .replace('ё', "е")
        .replace(['‑', '–', '—'], "-")
}
fn words(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        format!("{}…", s.chars().take(n).collect::<String>().trim_end())
    } else {
        s.to_owned()
    }
}
pub fn role(title: &str, body: &str) -> bool {
    let s = lower(title);
    let b = lower(body);
    if s.len() > 490
        || contains(
            &s,
            &[
                "курс ",
                "резюме",
                "как стать",
                "обучение",
                "стажировка",
                "подборка",
                "вакансий",
                "вакансии в городе",
                "сколько зарабатывает",
                "профессия ",
                "ищу работу",
                "зарплаты ",
                "работа системным",
                "jobs in ",
                "кто такой",
                "data analyst",
                "бизнес-тренер",
            ],
        )
    {
        return false;
    }
    if contains(
        &s,
        &[
            "системный аналитик",
            "системный бизнес-аналитик",
            "системный/бизнес-аналитик",
            "системного аналитика",
            "системная аналитика",
            "системный it-аналитик",
            "системный ит-аналитик",
            "systems analyst",
            "system analyst",
            "systems/business analyst",
            "аналитик интеграци",
        ],
    ) {
        return true;
    }
    let technical = [
        "интеграц",
        " api",
        "rest",
        "модел",
        "kafka",
        "soap",
        "микросервис",
        "data model",
        "integration",
        "microservice",
        "интерфейс",
    ]
    .iter()
    .filter(|w| b.contains(**w))
    .count()
        >= 2;
    technical
        && (s.starts_with("аналитик")
            || contains(
                &s,
                &[
                    "бизнес-аналитик",
                    "бизнес аналитик",
                    "ит-аналитик",
                    "it-аналитик",
                    "fullstack-аналитик",
                    "fullstack аналитик",
                    "business analyst",
                    "технолог-аналитик",
                    "ведущий аналитик",
                ],
            ))
}
fn excluded(text: &str) -> bool {
    static BAD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|[^\p{L}])(сбер(банк|тех|маркет|клауд|логистик|девайс|здоровье)?(а|у|е|ом|овский)?|sber\w*)(?:$|[^\p{L}])").unwrap()
    });
    BAD.is_match(text)
        || contains(
            &lower(text),
            &[
                "вакансия в архиве",
                "вакансия находится в архиве",
                "вакансия закрыта",
                "вакансия уже закрыта",
                "вакансия неактуальна",
                "вакансия больше не актуальна",
                "набор завершен",
                "job has expired",
                "no longer accepting",
                "position has been filled",
                "job not found",
                "резюме соискателя",
                "вакансия недоступна",
                "не нашли такую вакансию",
                "страница не найдена",
                "вакансия не найдена",
            ],
        )
}
pub fn candidate(h: &Hit) -> bool {
    let Some(u) = safe_url(&h.url) else {
        return false;
    };
    if excluded(&h.title) {
        return false;
    }
    role(&h.title, &h.snippet)
        || (contains(
            &lower(u.as_str()),
            &[
                "vacan", "career", "karera", "vakans", "job", "rabota", "sistem", "analiti",
                "analys", "/work/",
            ],
        ) && (role(&h.snippet, "")
            || contains(
                &lower(&h.snippet),
                &[
                    "системный аналитик",
                    "system analyst",
                    "системного аналитика",
                    "systems analyst",
                ],
            )
            || contains(&lower(u.path()), &["analiti", "analys"])))
}
fn employers() -> &'static Employers {
    static LIST: LazyLock<Employers> = LazyLock::new(|| {
        let mut m = Employers::new();
        for r in csv::ReaderBuilder::new()
            .delimiter(b';')
            .from_reader(include_bytes!("../assets/history.csv").as_slice())
            .records()
            .flatten()
        {
            if let Some(u) = safe_url(&r[5]) {
                m.insert(host(&u), r[3].into());
            }
        }
        for (h, n) in [
            ("job.mts.ru", "МТС"),
            ("career.rwb.ru", "RWB"),
            ("job.ozon.ru", "Ozon"),
            ("career.ozon.ru", "Ozon"),
            ("yandex.ru", "Яндекс"),
            ("yandex.com", "Яндекс"),
            ("careers.epam.com", "EPAM"),
            ("jobs.vk.company", "VK"),
            ("vk.company", "VK"),
            ("career.avito.com", "Авито"),
            ("career.avito.ru", "Авито"),
            ("alfabank.ru", "Альфа-Банк"),
            ("career.hse.ru", "ВШЭ"),
            ("jobs.tbank.ru", "Т-Банк"),
            ("career.hoff.ru", "Hoff"),
            ("careers.selectel.ru", "Selectel"),
            ("career.kaspersky.ru", "Лаборатория Касперского"),
        ] {
            m.insert(h.into(), n.into());
        }
        m
    });
    &LIST
}
fn sel(s: &str) -> Selector {
    Selector::parse(s).unwrap()
}
fn flat(h: &Html, s: &str) -> String {
    h.select(&sel(s))
        .next()
        .map(|n| {
            words(
                &n.descendants()
                    .filter_map(|x| {
                        let t = x.value().as_text()?;
                        if x.ancestors().any(|e| {
                            e.value().as_element().is_some_and(|e| {
                                matches!(
                                    e.name(),
                                    "script" | "style" | "svg" | "nav" | "footer" | "noscript"
                                )
                            })
                        }) {
                            None
                        } else {
                            Some(t.to_string())
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_default()
}
fn meta(h: &Html, s: &str) -> String {
    h.select(&sel(s))
        .next()
        .and_then(|n| n.attr("content"))
        .unwrap_or("")
        .trim()
        .to_string()
}
fn job_nodes<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
    if let Some(a) = v.as_array() {
        for x in a {
            job_nodes(x, out)
        }
    }
    if v["@type"] == "JobPosting"
        || v["@type"]
            .as_array()
            .is_some_and(|a| a.iter().any(|k| k == "JobPosting"))
    {
        out.push(v)
    }
    if let Some(g) = v.get("@graph") {
        job_nodes(g, out)
    }
}
fn same_site(source: &Url, src: &str) -> bool {
    safe_url(src).is_some_and(|u| {
        let parent = host(&u);
        let domain = host(source);
        domain == parent
            || (parent.split('.').next().unwrap_or("").len() >= 3
                && domain.ends_with(&format!(".{parent}")))
    })
}
fn plain(s: &str) -> String {
    words(
        &Html::parse_fragment(s)
            .root_element()
            .text()
            .collect::<Vec<_>>()
            .join(" "),
    )
}
fn salary(text: &str) -> (String, bool) {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:(?:от|до)\s+)?\d{2,3}\s?\d{3}(?:\s*(?:-|–|—|до)\s*\d{2,3}\s?\d{3})?\s*(?:₽|руб\.?|RUB)(?:\s+(?:на руки|net|gross|до вычета налогов|после вычета налогов))?").unwrap()
    });
    let Some(found) = RE.find(text) else {
        return (String::new(), false);
    };
    let s = found.as_str();
    let l = lower(s);
    let val = l
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit() || c.is_whitespace())
        .filter(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse::<u32>()
        .unwrap_or(0);
    (
        s.into(),
        val >= 260000 && !l.starts_with("до") && contains(&l, &["на руки", "net", "после вычета"]),
    )
}
pub fn tags(text: &str) -> Vec<String> {
    let s = lower(text);
    [
        (
            "Платежи",
            &[
                "платеж",
                "платежн",
                "сбп",
                "эквайр",
                "процессинг",
                "payments",
                "payment ",
                "перевод",
                "банковских карт",
            ][..],
        ),
        (
            "Интеграции",
            &[
                "интеграц",
                " api",
                "rest",
                "grpc",
                "soap",
                "kafka",
                "integration",
                "rabbitmq",
            ][..],
        ),
        ("Микросервисы", &["микросервис", "microservice"][..]),
    ]
    .iter()
    .filter(|(_, ws)| contains(&s, ws))
    .map(|(k, _)| k.to_string())
    .collect()
}
// Some employers put several vacancies in one accordion. Treat the nearest
// section as a single posting and never copy the shared search snippet into it.
fn sections(doc: &Html) -> Vec<Value> {
    let mut sections = Vec::new();
    let cards=sel("article, section, details, .accordion-item, .vacancy__item, .vacancy-item, .job-item, [itemtype$='JobPosting']");
    let headings = sel("h2, h3, h4, h5, summary, .vacancy__item-content-left, [itemprop='title']");
    for card in doc.select(&cards) {
        if card.select(&cards).next().is_some() {
            continue;
        }
        let Some(heading) = card.select(&headings).next() else {
            continue;
        };
        let title = words(&heading.text().collect::<Vec<_>>().join(" "));
        let body = words(&card.text().collect::<Vec<_>>().join(" "));
        if !role(&title, &body)
            || body.chars().count() < 32
            || !contains(
                &lower(&body),
                &[
                    "обязанност",
                    "что предстоит",
                    "резюме",
                    "требования",
                    "что делать",
                    "мы ищем",
                    "apply",
                    "requirements",
                    "responsibilities",
                    "нужен ",
                    "ищем ",
                    "отклик",
                    "what awaits",
                ],
            )
        {
            continue;
        }
        let id = card
            .attr("data-job-id")
            .or_else(|| card.attr("data-vacancy-id"))
            .unwrap_or("");
        sections.push(serde_json::json!({"title":title,"description":truncate(&body,26000),"identifier":{"value":id},"localSection":true}));
    }
    sections
}

// The seed names are editorial summaries of the original shared listings.
// Keep the original three Fintech positions and ST.by entry in their archive.
fn listing_key(base: &str, domain: &str, title: &str, body: &str, v: &Value) -> String {
    let t = lower(title);
    let b = lower(body);
    let alias = match (domain, t.as_str()) {
        ("fintech.ru", "системный аналитик")
            if b.contains("centos") && b.contains("виртуализац") =>
        {
            Some("системный аналитик · инфраструктура")
        }
        ("fintech.ru", "системный аналитик")
            if b.contains("bpmn")
                && (b.contains("моделир") || b.contains("автоматизируемых процессов")) =>
        {
            Some("системный аналитик · bpmn")
        }
        ("fintech.ru", "системный аналитик в департамент разработки по") => {
            Some("системный аналитик в департамент разработки по")
        }
        ("st.by", "middle business analyst") if b.contains("banking software") => {
            Some("middle business analyst · банковское по")
        }
        _ => None,
    };
    let root = base.split('#').next().unwrap_or(base);
    if let Some(alias) = alias {
        return format!("{root}#{alias}");
    }
    let identifier = v["identifier"].get("value").unwrap_or(&v["identifier"]);
    if identifier.is_number() || identifier.as_str().is_some_and(|s| !s.trim().is_empty()) {
        return format!("{root}#id={identifier}");
    }
    let context = b.split_whitespace().take(50).collect::<Vec<_>>().join(" ");
    format!("{root}#{t}|{context}")
}

pub fn extract(hit: &Hit, html: &str, extra: &Employers, date: &str) -> Vec<Job> {
    let Some(u) = safe_url(&hit.url) else {
        return vec![];
    };
    let domain = host(&u);
    let known = extra.get(&domain).or_else(|| employers().get(&domain));
    let doc = Html::parse_document(html);
    let data: Vec<Value> = doc
        .select(&sel("script[type='application/ld+json']"))
        .filter_map(|el| serde_json::from_str(&el.inner_html()).ok())
        .collect();
    let mut nodes = vec![];
    for d in &data {
        job_nodes(d, &mut nodes)
    }
    let h1 = flat(&doc, "h1");
    let head = flat(&doc, "title");
    let desc = meta(
        &doc,
        "meta[name='description'],meta[property='og:description']",
    );
    let brand = meta(&doc, "meta[property='og:site_name']");
    let mut page = flat(&doc, "main,article,[itemprop=description]");
    if page.is_empty() {
        page = flat(&doc, "body")
    }
    let page = truncate(&page, 26000);
    let shared = identity(&hit.url, "").is_ok_and(|s| s.ends_with('#'));
    let fragments = if nodes.is_empty() && (shared || !role(&h1, &page)) {
        sections(&doc)
    } else {
        Vec::new()
    };
    nodes.extend(fragments.iter());
    let many = shared || nodes.len() > 1 || !fragments.is_empty();
    if !many
        && excluded(&format!(
            "{} {} {} {} {} {}",
            hit.title,
            hit.snippet,
            h1,
            head,
            desc,
            truncate(&page, 650)
        ))
    {
        return vec![];
    }
    if nodes.is_empty() {
        nodes.push(&Value::Null);
    }
    let mut out = vec![];
    for v in nodes {
        let structured = !v.is_null();
        if v["validThrough"]
            .as_str()
            .and_then(|s| s.get(..10))
            .is_some_and(|s| s < date)
        {
            continue;
        }
        let org = &v["hiringOrganization"];
        let name = org["name"].as_str().unwrap_or("");
        let company = if !name.is_empty() {
            name.to_owned()
        } else if let Some(n) = known {
            n.clone()
        } else if !brand.is_empty() {
            brand.clone()
        } else {
            domain.clone()
        };
        let title = words(
            v["title"]
                .as_str()
                .unwrap_or(if !h1.is_empty() { &h1 } else { &head }),
        );
        let body = if v["localSection"] == true {
            v["description"].as_str().unwrap_or_default().into()
        } else if structured {
            plain(v["description"].as_str().unwrap_or(""))
        } else {
            words(&format!("{desc} {page}"))
        };
        let context = if many {
            format!("{title} {body}")
        } else {
            format!("{title} {body} {}", hit.snippet)
        };
        if !role(&title, &context) || excluded(&format!("{company} {context}")) {
            continue;
        }
        let norm = lower(&context);
        let career = contains(
            &lower(u.as_str()),
            &[
                "vacan",
                "career",
                "/job",
                "job.",
                "jobs.",
                "rabota.",
                "/karera",
                "/work/",
                "vakansi",
                "/position",
                "/opening",
                "/team/",
            ],
        );
        let application = contains(
            &lower(&body),
            &[
                "отклик",
                "обязанност",
                "что предстоит",
                "резюме",
                "требования",
                "что делать",
                "мы ищем",
                "apply",
                "requirements",
                "responsibilities",
                "нужен ",
                "ищем ",
            ],
        );
        if !structured && (!career || !application || body.chars().count() < 32) {
            continue;
        }
        let proof = structured
            && !name.is_empty()
            && ["sameAs", "url"]
                .iter()
                .any(|k| org[k].as_str().is_some_and(|s| same_site(&u, s)));
        let trust = known.is_some() || proof;
        let url = if let Some(link) = v["url"].as_str() {
            let Ok(dest) = u.join(link) else { continue };
            if safe_url(dest.as_str()).is_none() || host(&dest) != domain {
                continue;
            }
            dest.to_string()
        } else {
            hit.url.clone()
        };
        let Ok(mut key) = identity(&url, &title) else {
            continue;
        };
        if many && (url == hit.url || key.contains('#')) {
            key = listing_key(&key, &domain, &title, &body, v)
        }
        let remote = v["jobLocationType"] == "TELECOMMUTE"
            || contains(&norm, &["удален", "из дома", "remote", "дистанционн"]);
        let mode = if contains(
            &norm,
            &[
                "без удален",
                "нет удален",
                "только офис",
                "строго в офисе",
                "только в офисе",
                "не предусмотрена удален",
                "on-site only",
            ],
        ) {
            "Офис"
        } else if contains(
            &norm,
            &["гибрид", "hybrid", "1 день в офисе", "дня в офисе"],
        ) {
            "Гибрид"
        } else if remote {
            "Удалённо"
        } else if contains(&norm, &["в офисе", "офисный", "on-site"]) {
            "Офис"
        } else {
            "Уточнить"
        };
        let loc = &v["jobLocation"];
        let loc = loc.get(0).unwrap_or(loc);
        let city = loc["address"]["addressLocality"]
            .as_str()
            .unwrap_or_else(|| {
                [
                    "Владикавказ",
                    "Москва",
                    "Санкт-Петербург",
                    "Новосибирск",
                    "Ташкент",
                    "Екатеринбург",
                    "Казань",
                    "Алматы",
                    "Бишкек",
                    "Минск",
                ]
                .into_iter()
                .find(|c| norm.contains(&lower(c)))
                .unwrap_or("")
            });
        let (mut pay, ok) = salary(&context);
        if pay.is_empty() {
            let bs = &v["baseSalary"];
            let val = &bs["value"];
            let unit = val["unitText"].as_str().unwrap_or("");
            let currency = bs["currency"].as_str().unwrap_or("");
            let amount = |v: &Value| {
                if v.is_number() {
                    v.to_string()
                } else {
                    v.as_str().unwrap_or_default().into()
                }
            };
            let a = amount(&val["minValue"]);
            let b = amount(&val["maxValue"]);
            let single = amount(&val["value"]);
            let prices = match (a.is_empty(), b.is_empty()) {
                (false, false) => format!("{a}–{b}"),
                (false, true) => format!("от {a}"),
                (true, false) => format!("до {b}"),
                _ => single,
            };
            if !prices.is_empty() {
                pay = words(&format!("{prices} {currency} {unit}"))
            }
        }
        let mut labels = tags(&context);
        if ok {
            labels.push("От 260 тыс. на руки".into())
        }
        let mut note = vec![];
        if !trust {
            note.push("Принадлежность домена работодателю не подтверждена. Ссылка скрыта.")
        }
        if mode == "Удалённо" {
            note.push("Уточните возможность работы из Владикавказа.")
        }
        if contains(
            &lower(&company),
            &[
                "aston",
                "интегратор",
                "integrator",
                "simbirsoft",
                "ibs",
                "softline",
            ],
        ) || norm.contains("заказчик")
        {
            note.push("Проверьте конечного заказчика.")
        }
        if page.chars().count() < 50 && !structured {
            note.push("Видно только краткое описание сайта.")
        }
        out.push(Job {
            key,
            company: truncate(&company, 80),
            title: truncate(&title, 180),
            url,
            mode: mode.into(),
            city: city.to_string(),
            salary: pay,
            description: truncate(&body, 520),
            note: note.join(" "),
            first: date.into(),
            status: if trust { "new" } else { "review" }.into(),
            tags: labels,
            ..Default::default()
        });
    }
    out
}
