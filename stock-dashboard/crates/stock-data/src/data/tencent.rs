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

/// 总览页 6 大指数的腾讯 key（顺序即展示顺序，与东财 INDEX_SECIDS 一致）
pub const INDEX_KEYS: [&str; 6] = [
    "sh000001", // 上证指数 → secid 1.000001
    "sz399001", // 深证成指 → 0.399001
    "sz399006", // 创业板指 → 0.399006
    "sh000688", // 科创50 → 1.000688
    "sh000300", // 沪深300 → 1.000300
    "sh000016", // 上证50 → 1.000016
];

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

    async fn get_text(&self, q: &str) -> Result<String> {
        let url = format!("{QT_URL}={q}");
        let resp = self.http.get(&url).send().await?;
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
        let text = self.get_text(&INDEX_KEYS.join(",")).await?;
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
            let text = self.get_text(&batch.join(",")).await?;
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
