use crate::filter::safe_url;
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{IpAddr, ToSocketAddrs};
use std::process::{Command, Stdio};
use url::Url;

#[derive(Clone, Debug)]
pub struct Hit {
    pub url: String,
    pub title: String,
    pub snippet: String,
}

pub fn decode(body: &str) -> Result<Vec<Hit>> {
    let json: Value = serde_json::from_str(body).context("Вместо JSON получен другой формат")?;
    let bytes = STANDARD.decode(json["rawData"].as_str().context("Нет rawData в ответе")?)?;
    let xml = roxmltree::Document::parse(std::str::from_utf8(&bytes)?)?;
    let response = xml
        .descendants()
        .find(|n| n.has_tag_name("response"))
        .context("Не найден элемент response")?;
    if let Some(e) = response.descendants().find(|n| n.has_tag_name("error")) {
        let code = e.attribute("code").unwrap_or("?");
        if code == "15" {
            return Ok(vec![]);
        }
        bail!("Ошибка XML поисковика, код {code}")
    }
    let text = |n: roxmltree::Node<'_, '_>| {
        n.descendants()
            .filter(|x| x.is_text())
            .filter_map(|x| x.text())
            .collect::<String>()
            .trim()
            .to_owned()
    };
    let mut out = vec![];
    for d in response.descendants().filter(|n| n.has_tag_name("doc")) {
        let get = |tag: &str| {
            d.children()
                .find(|n| n.has_tag_name(tag))
                .map(text)
                .unwrap_or_default()
        };
        let url = get("url");
        if url.is_empty() {
            continue;
        }
        let snippet = d
            .descendants()
            .filter(|n| n.has_tag_name("passage"))
            .map(text)
            .collect::<Vec<_>>()
            .join(" ");
        out.push(Hit {
            url,
            title: get("title"),
            snippet,
        });
    }
    ensure!(
        !out.is_empty()
            || response
                .descendants()
                .any(|e| e.has_tag_name("found") && text(e) == "0"),
        "Ответ без документов. Проверьте формат XML"
    );
    Ok(out)
}

// The system curl uses the local certificate trust store. The Yandex key is
// passed only on stdin to a fixed endpoint. Never follow API redirects.
fn curl() -> Command {
    let mut c = Command::new("/usr/bin/curl");
    c.args([
        "-q",
        "--silent",
        "--show-error",
        "--globoff",
        "--proto",
        "=https",
        "--connect-timeout",
        "5",
    ])
    .env_remove("YANDEX_API_KEY")
    .env_remove("VM_API_KEY");
    c
}
fn transfer(c: &mut Command, auth: Option<&str>, limit: usize) -> Result<(u16, String)> {
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Не удалось запустить системный curl")?;
    let mut stdin = child.stdin.take().unwrap();
    if let Some(key) = auth {
        writeln!(stdin, "Authorization: Api-Key {key}")?;
    }
    drop(stdin);
    let mut bytes = Vec::new();
    child
        .stdout
        .take()
        .unwrap()
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    let status = child.wait()?;
    ensure!(bytes.len() <= limit, "Слишком большой ответ");
    ensure!(
        status.success(),
        "Нет ответа по HTTPS, код curl {}",
        status.code().unwrap_or(-1)
    );
    let s = String::from_utf8_lossy(&bytes);
    let (content, code) = s.rsplit_once('\n').context("Нет статуса HTTP")?;
    Ok((code.parse()?, content.to_owned()))
}
pub fn request(folder: &str, query: &str, key: &str) -> Result<Vec<Hit>> {
    let data = json!({"query":{"searchType":"SEARCH_TYPE_RU","queryText":query,"page":"0","fixTypoMode":"FIX_TYPO_MODE_OFF"},"groupSpec":{"groupMode":"GROUP_MODE_DEEP","groupsOnPage":"40","docsInGroup":"2"},"maxPassages":"3","l10n":"LOCALIZATION_RU","folderId":folder,"responseFormat":"FORMAT_XML"});
    let mut cmd = curl();
    cmd.args([
        "--max-time",
        "25",
        "--write-out",
        "\n%{http_code}",
        "--header",
        "@-",
        "--header",
        "Content-Type: application/json",
        "--data-binary",
        &data.to_string(),
        "https://searchapi.api.cloud.yandex.net/v2/web/search",
    ]);
    let (code, body) = transfer(&mut cmd, Some(key), 8_000_000)?;
    match code{
 200=>decode(&body),
 401|403=>bail!("HTTP {code}. Проверьте ключ, каталог, роль search-api.webSearch.user и платёжный аккаунт"),
 429=>bail!("HTTP 429. Яндекс ограничил частоту или квоту"),
 _=>bail!("Яндекс вернул HTTP {code}"),
 }
}

pub fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a, b, c, _] = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_documentation()
                || a == 0
                || a >= 224
                || (a == 100 && (64..128).contains(&b))
                || (a == 198 && (b == 18 || b == 19))
                || (a == 192 && b == 0 && c == 0))
        }
        IpAddr::V6(v) => {
            let s = v.segments();
            (s[0] & 0xe000) == 0x2000
                && !(s[0] == 0x2001 && matches!(s[1], 0 | 0x0db8))
                && s[0] != 0x2002
        }
    }
}

// Validate and pin each public destination, including redirects.
pub fn page(hit: &Hit) -> Result<(Hit, String)> {
    let mut url = safe_url(&hit.url).context("Недопустимый адрес")?;
    for _ in 0..4 {
        let host = url.host_str().unwrap();
        let ip = (host, 443)
            .to_socket_addrs()?
            .map(|a| a.ip())
            .filter(|ip| public_ip(*ip))
            .min_by_key(|i| i.is_ipv6())
            .context("Нет публичного адреса")?;
        let pinned = match ip {
            IpAddr::V4(i) => i.to_string(),
            IpAddr::V6(i) => format!("[{i}]"),
        };
        let mut cmd = curl();
        cmd.args([
            "--max-time",
            "10",
            "--noproxy",
            "*",
            "--compressed",
            "--resolve",
            &format!("{host}:443:{pinned}"),
            "--user-agent",
            "VacancyMonitor/0.1 (personal job search)",
            "--write-out",
            "\n%{redirect_url}\n%{http_code}",
            url.as_str(),
        ]);
        let (code, full) = transfer(&mut cmd, None, 4_000_000)?;
        let (body, next) = full.rsplit_once('\n').context("Неизвестный ответ сайта")?;
        if (300..400).contains(&code) {
            let target = Url::parse(next)?;
            url = safe_url(target.as_str()).context("Переход исключён")?;
            continue;
        }
        ensure!(code == 200, "Сайт вернул HTTP {code}");
        let mut result = hit.clone();
        result.url = url.into();
        return Ok((result, body.to_owned()));
    }
    bail!("Слишком много перенаправлений")
}
