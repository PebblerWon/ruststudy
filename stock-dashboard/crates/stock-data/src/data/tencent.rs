//! 腾讯财经行情快照（qt.gtimg.cn）。
//!
//! 为什么行情快照走腾讯而其余留在东财（2026-11-27）：
//! push2 的 WAF 对程序化客户端随机断连（已实测 IPv4/IPv6 节点轮流进坏
//! 窗口，任何固定协议族的 client 都会撞上另一族的坏窗口；东财侧
//! 坏窗口时靠轮询层 backoff 自动重试下一轮），
//! 腾讯接口与 web 版（stock-web/stock-sdk providers/tencent）同源，长期稳定；
//! 资金流/北向/板块/分时腾讯无对应接口，仍走东财（push2his/datacenter 一直稳定）。
//!
//! 接口契约：GET https://qt.gtimg.cn/q=<key1>,<key2>...
//! 响应为 GBK 编码文本，每行 `v_<key>="<f0~f1~...~>"`，`~` 分隔。
//! 关键字段（与 web 版 parseFullQuote 同源）：f[1]名称 f[2]代码 f[3]现价
//! f[31]涨跌额 f[32]涨跌% f[37]成交额(万元)。

use std::time::Duration;

use crate::common::error::{DataError, Result};
use crate::common::models::{IndexQuote, MarketSnapshot};
use crate::common::types::{SearchResult, SearchResultType};

/// 总览页 6 大指数的腾讯 key（顺序即展示顺序，与东财 INDEX_SECIDS 一致）
pub const INDEX_KEYS: [&str; 6] = [
    "sh000001", // 上证指数 → secid 1.000001
    "sz399001", // 深证成指 → 0.399001
    "sz399006", // 创业板指 → 0.399006
    "sh000688", // 科创50 → 1.000688
    "sh000300", // 沪深300 → 1.000300
    "sh000016", // 上证50 → 1.000016
];
/** Smartbox 搜索接口基础 URL */
const SEARCH_URL: &str = "https://smartbox.gtimg.cn/s3/";

const QT_URL: &str = "https://qt.gtimg.cn/q";
/// 覆盖到 f[37]（成交额）；web 版 filterTencentRows 同款完整性门槛
const MIN_FIELDS: usize = 38;
/// 全市场批量行情的每批代码数。实测一批 500 只：URL ~4.5KB、
/// 响应 ~238KB 均无压力（2026-11-27）
const BATCH_SIZE: usize = 500;

#[derive(Clone)]
pub struct TencentClient {
    http: reqwest::Client,
}

impl TencentClient {
    pub fn new() -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/126.0.0.0 Safari/537.36")
            .timeout(Duration::from_secs(10))
            .build()?;
        Ok(Self { http })
    }

    /// GET 文本接口并按 GBK 解码。qt.gtimg 与 smartbox 均为 GBK 文本协议，
    /// 共用一个入口；调用方传【完整 URL】（本方法不再拼前缀）。
    async fn get_text(&self, url: &str) -> Result<String> {
        let resp = self.http.get(url).send().await?;
        let bytes = resp.error_for_status()?.bytes().await?;
        // qt.gtimg 返回 GBK；web 版用 TextDecoder('gbk')，此处等价
        let (text, _, had_errors) = encoding_rs::GBK.decode(&bytes);
        if had_errors {
            tracing::warn!("tencent quote GBK decode had errors");
        }
        Ok(text.into_owned())
    }

    /// 指数快照（6 大指数一次请求）。IndexQuote.market 沿用东财 f13 语义
    /// （1=沪、0=深），app 侧 `market.code` 的 secid 拼接逻辑不受影响。
    pub async fn index_quotes(&self) -> Result<Vec<IndexQuote>> {
        let text = self
            .get_text(&format!("{QT_URL}={}", INDEX_KEYS.join(",")))
            .await?;
        parse_rows(&text, &INDEX_KEYS)
            .into_iter()
            .map(|(key, f)| {
                let num = |i: usize| -> Result<f64> {
                    f.get(i)
                        .and_then(|s| s.trim().parse().ok())
                        .ok_or_else(|| DataError::Api(format!("tencent {key} 缺字段 f[{i}]")))
                };
                let market = if key.starts_with("sh") { "1" } else { "0" };
                Ok(IndexQuote {
                    code: f[2].to_string(),
                    market: market.to_string(),
                    name: f[1].to_string(),
                    price: num(3)?,
                    change: num(31)?,
                    change_pct: num(32)?,
                    // 腾讯万元 → 亿（与东财 yuan_to_yi 后同口径）
                    amount: num(37)? / 1e4,
                })
            })
            .collect()
    }

    /// 全市场行情统计。代码列表由调用方提供（东财 linkdiary 24h 缓存，
    /// 元素自带 sh/sz/bj 前缀，可直接当腾讯 key 用）。
    /// 每批 500 只分批拉，12 批串行 ≈ 1-2s，替代东财 push2 clist 的
    /// 12 页分页（12.5s/轮且受 WAF 坏窗口影响）。
    /// 统计口径与东财版对齐：现价解析失败或为 0（停牌/退市档案行）
    /// 不计入，保证 up+down+flat == total；涨跌停沿用 ≥9.9% 近似。
    pub async fn market_snapshot(&self, codes: &[String]) -> Result<MarketSnapshot> {
        if codes.is_empty() {
            return Err(DataError::Api("股票代码列表为空".into()));
        }
        // (涨跌幅%, 成交额万元)
        let mut rows: Vec<(f64, f64)> = Vec::with_capacity(codes.len());
        for batch in codes.chunks(BATCH_SIZE) {
            let wanted: Vec<&str> = batch.iter().map(String::as_str).collect();
            let text = self
                .get_text(&format!("{QT_URL}={}", batch.join(",")))
                .await?;
            for (_key, f) in parse_rows(&text, &wanted) {
                // f[3] 现价：解析失败或为 0 视为停牌/退市档案行，不计入统计
                if !matches!(
                    f.get(3).and_then(|s| s.trim().parse::<f64>().ok()),
                    Some(p) if p > 0.0
                ) {
                    continue;
                }
                let pct: f64 = f.get(32).and_then(|s| s.trim().parse().ok()).unwrap_or(0.0);
                let amount_wan: f64 = f.get(37).and_then(|s| s.trim().parse().ok()).unwrap_or(0.0);
                rows.push((pct, amount_wan));
            }
        }

        Ok(MarketSnapshot {
            total: rows.len(),
            up_count: rows.iter().filter(|(p, _)| *p > 0.0).count(),
            down_count: rows.iter().filter(|(p, _)| *p < 0.0).count(),
            flat_count: rows.iter().filter(|(p, _)| *p == 0.0).count(),
            limit_up: rows.iter().filter(|(p, _)| *p >= 9.9).count(),
            limit_down: rows.iter().filter(|(p, _)| *p <= -9.9).count(),
            // 腾讯万元 → 亿（与东财版 yuan→亿 同口径）
            total_amount: rows.iter().map(|(_, a)| a).sum::<f64>() / 1e4,
        })
    }

    /// 搜索关键词（代码/名称/拼音），同源 web 版 stock-sdk providers/tencent/search.ts。
    /// 接口只认 UTF-8 百分号编码的中文（实测 GBK 编码返回 v_hint="N"），
    /// reqwest/url 按 WHATWG 规范自动做 UTF-8 编码，直接拼原字符即可。
    /// 响应中文名称是 \uXXXX 转义（web 版 decodeUnicode 同源），parse_smartbox_rows 内解码。
    /// 想看原始响应：跑 tests::test_search（cargo test -p stock-data -- --ignored --nocapture）。
    pub async fn search(&self, keyword: &str) -> Result<Vec<SearchResult>> {
        if keyword.is_empty() {
            return Ok(vec![]);
        }
        let url = format!("{SEARCH_URL}?v=2&t=all&q={keyword}");
        let text = self.get_text(&url).await?;
        Ok(filter_domestic(parse_smartbox_rows(&text)))
    }
}

/// 解析响应文本：只接受请求过的 key（web 版 filterTencentRows 的 wanted 语义，
/// 防 v_pv_none_match 空壳行），字段数不足 MIN_FIELDS 的整行丢弃。
/// 字段切片借用自 text；wanted 只做查找不进返回值。
fn parse_rows<'a>(text: &'a str, wanted: &[&str]) -> Vec<(String, Vec<&'a str>)> {
    text.split(';')
        .filter_map(|line| {
            let line = line.trim();
            let (key, inner) = line.split_once("=\"")?;
            let key = key.strip_prefix("v_")?;
            if !wanted.contains(&key) {
                return None;
            }
            let inner = inner.strip_suffix('"')?;
            let fields: Vec<&str> = inner.split('~').collect();
            if fields.len() < MIN_FIELDS {
                return None;
            }
            Some((key.to_string(), fields))
        })
        .collect()
}

/// 解码 smartbox 名称字段的 `\uXXXX` 转义为中文。
/// 注意：`\uXXXX` 是 Unicode 转义（每个是 UTF-16 码元），不是 UTF-8；
/// 统一收进码元流后 String::from_utf16_lossy 一次转换，代理对自动合并，
/// 非法序列替换为 U+FFFD（web 版 decodeUnicode 同源）。
fn decode_unicode_escapes(s: &str) -> String {
    let mut units: Vec<u16> = Vec::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'u') => {
                chars.next();
                let hex: String = chars.by_ref().take(4).collect();
                // 位数不足/非十六进制时替换为 U+FFFD，与 lossy 语义一致
                units.push(u16::from_str_radix(&hex, 16).unwrap_or(0xFFFD));
            }
            c => {
                // char::encode_utf16 写入栈缓冲（1~2 个码元）后拷入码元流
                let mut buf = [0u16; 2];
                units.extend_from_slice(c.encode_utf16(&mut buf));
            }
        }
    }
    String::from_utf16_lossy(&units)
}

/// 解析 smartbox 的 v_hint 行：
/// `v_hint="<市场>~<代码>~<名称\uXXXX>~<拼音>~<类型>^<记录2>..."`，
/// 记录用 `^` 分隔、字段用 `~` 分隔；未命中为 `v_hint="N"`，空为 `v_hint=""`，
/// 两者均返回空 vec（与 web 版 parseSearchResult 同源）。
fn parse_smartbox_rows(text: &str) -> Vec<SearchResult> {
    let Some((key, raw)) = text.trim().split_once("=\"") else {
        return vec![];
    };
    if key.strip_prefix("v_") != Some("hint") {
        return vec![];
    }
    // 内容不含引号，取第一个引号前的部分即可兼容结尾带不带 `;` 两种形态
    let raw = raw.split('"').next().unwrap_or("");
    if raw.is_empty() || raw == "N" {
        return vec![];
    }
    raw.split('^')
        .filter(|r| !r.is_empty())
        .map(|r| {
            let fields: Vec<&str> = r.split('~').collect();
            // 字段: 0-市场, 1-代码, 2-名称(\uXXXX 转义), 3-拼音, 4-类型；
            // get 缺字段时给空串，不能 panic（曾经 fields[4] 直接越界）
            let get = |i: usize| fields.get(i).copied().unwrap_or("");
            SearchResult {
                code: format!("{}{}", get(0), get(1)),
                name: decode_unicode_escapes(get(2)),
                market: get(0).to_string(),
                // 保留上游原始类型字符串以维持向后兼容
                result_type: get(4).to_string(),
                // 标准化后的资产分类，便于跨数据源统一判断
                category: Some(normalize_search_type(get(4))),
            }
        })
        .collect()
}

/// 搜索结果市场白名单：只留 A 股 sh/sz/bj。
/// smartbox 的 t=all 会混入美股 us、港股 hk、场内基金 jj、期货外汇等杂项
/// 前缀；app 侧 DetailTarget::from_search 只认 sh/sz/bj 且只认 Stock/Index，
/// 其余全是点不动的死结果，在数据层源头拦掉（白名单而非黑名单——
/// 拉黑 us|hk 永远拦不全，未知前缀只多不少）。
/// 港股暂拦：from_search 对 hk 恒 None；将来做港股详情页后把
/// "hk" 加回此白名单即可。
fn filter_domestic(rows: Vec<SearchResult>) -> Vec<SearchResult> {
    rows.into_iter()
        .filter(|r| matches!(r.market.as_str(), "sh" | "sz" | "bj"))
        .collect()
}

fn normalize_search_type(raw_type: &str) -> SearchResultType {
    let upper = raw_type.to_uppercase();

    // 顺序很关键：QDII-ETF / QDII-LOF 等以 QDII 开头的复合类型必须先归到基金
    if upper.starts_with("QDII")
        || upper.starts_with("ETF")
        || upper.starts_with("LOF")
        || upper.starts_with("KJ")
        || upper.starts_with("JJ")
        || upper.contains("FUND")
    {
        return SearchResultType::Fund;
    }
    if upper.starts_with("GP") || upper.contains("STOCK") {
        return SearchResultType::Stock;
    }
    if upper == "ZS" || upper.contains("INDEX") {
        return SearchResultType::Index;
    }
    if upper.starts_with("ZQ") || upper.contains("BOND") {
        return SearchResultType::Bond;
    }
    if upper.starts_with("QH") || upper.contains("FUTURE") {
        return SearchResultType::Futures;
    }
    if upper.starts_with("QZ") || upper.contains("OPTION") {
        return SearchResultType::Option;
    }

    SearchResultType::Other
}
#[cfg(test)]
mod tests {
    use super::*;

    /// 手动冒烟：直连腾讯 smartbox，验证 HTTP 层与 v_hint 解析（断网预期失败）。
    /// 默认不随 cargo test 跑，避免套件依赖外网。另：cargo test 默认捕获
    /// stdout，通过的测试不回显 println，必须加 --nocapture 才看得到：
    /// `cargo test -p stock-data -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "直连外网接口，手动冒烟用"]
    async fn test_search() {
        let client = TencentClient::new().unwrap();
        // 与 search() 同源 URL（get_text 已改为通用入口，传完整 URL）
        let url = format!("{SEARCH_URL}?v=2&t=all&q=兴业");
        let text = client.get_text(&url).await.expect("请求失败");
        println!("===== smartbox 原始响应 =====\n{text}");

        let rows = client.search("兴业").await.unwrap();
        println!("===== search 解析后 {} 行 =====", rows.len());
        for r in &rows {
            println!("{} {} {:?} {:?}", r.code, r.name, r.result_type, r.category);
        }
        // 冒烟断言：真命中（非 none_match 空壳），且 \uXXXX 已解码为中文
        assert!(!text.contains("none_match"), "smartbox 未命中：{text}");
        assert!(
            rows.iter().any(|r| r.name == "兴业银行"),
            "应包含兴业银行，实际：{rows:?}"
        );
    }

    /// 纯解析单测：固定响应文本，不依赖外网，默认套件直接跑。
    #[test]
    fn parse_smartbox_hint() {
        let text = "v_hint=\"sh~601166~\\u5174\\u4e1a\\u94f6\\u884c~xyyh~GP-A^jj~000963~\\u5174\\u4e1a\\u591a\\u7b56\\u7565\\u6df7\\u5408~xydclhh~KJ\"";
        let rows = parse_smartbox_rows(text);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].code, "sh601166");
        assert_eq!(rows[0].name, "兴业银行");
        assert_eq!(rows[0].result_type, "GP-A");
        assert!(matches!(rows[0].category, Some(SearchResultType::Stock)));
        // 未命中/空结果/空壳 key 都返回空 vec，且不能 panic
        assert!(parse_smartbox_rows("v_hint=\"N\";").is_empty());
        assert!(parse_smartbox_rows("v_hint=\"\";").is_empty());
        assert!(parse_smartbox_rows("v_pv_none_match=\"1\";").is_empty());
    }

    /// 市场白名单：A股三市保留，境外/基金/未知前缀拦掉。
    #[test]
    fn filter_domestic_markets() {
        let mk = |market: &str| SearchResult {
            code: format!("{market}000001"),
            name: "x".into(),
            market: market.into(),
            result_type: "GP-A".into(),
            category: Some(SearchResultType::Stock),
        };
        let rows = vec![mk("sh"), mk("us"), mk("sz"), mk("hk"), mk("bj"), mk("jj")];
        let kept = filter_domestic(rows);
        let markets: Vec<&str> = kept.iter().map(|r| r.market.as_str()).collect();
        assert_eq!(markets, vec!["sh", "sz", "bj"]);
    }

    /// \uXXXX 转义解码单测：BMP 字符、代理对、混合字面量、非法序列。
    #[test]
    fn decode_unicode_escapes_basics() {
        assert_eq!(decode_unicode_escapes("\\u5174\\u4e1a"), "兴业");
        // 代理对：U+20BB7（𠮷）= \uD842\uDFB7，两个码元合成一个字符
        assert_eq!(decode_unicode_escapes("\\uD842\\uDFB7"), "𠮷");
        assert_eq!(decode_unicode_escapes("A\\u5174B"), "A兴B");
        // 非法十六进制不 panic，替换为 U+FFFD
        assert_eq!(decode_unicode_escapes("\\uZZZZ"), "\u{FFFD}");
    }
}
