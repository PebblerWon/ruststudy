use crate::common::error::{DataError, Result};
use crate::common::models::*;
use crate::data::cache::{AnyTtlCach, cache_prefix};
use crate::data::eastmoney_types as raw;
use crate::data::normalize as norm;
use reqwest::Url;
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                  (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";
const REFERER: &str = "https://quote.eastmoney.com/center/gridlist.html";

const A_SHARE_LIST_URL: &str = "https://assets.linkdiary.cn/shares/zh_a_list.json";

const BASE_DC: &str = "https://datacenter-web.eastmoney.com/api/data/v1/get";

const HIS_UT: &str = "b2884a393a59ad64002292a3e90d46a5";

const EM_BOARD_LIST_URL: &str = "https://17.push2.eastmoney.com/api/qt/clist/get";
const EM_BOARD_KLINE_URL: &str = "https://7.push2his.eastmoney.com/api/qt/stock/kline/get";
const EM_BOARD_TRENDS_URL: &str = "https://push2his.eastmoney.com/api/qt/stock/trends2/get";

#[derive(Clone)]
pub struct EastmoneyClient {
    http: reqwest::Client,
    limiter: TokenBucket,   // 令牌桶限速器
    base_q: String,         // push2 域名（实时快照类）
    base_his: String,       // push2his 域名（K 线/分时类）
    base_dc: String,        // datacenter-web 域名（K 线/分时类）
    cache: Arc<AnyTtlCach>, // 缓存
}

impl EastmoneyClient {
    pub fn new() -> Result<Self> {
        Self::with_base_url(
            "https://push2.eastmoney.com/api/qt".into(),
            "https://push2his.eastmoney.com/api/qt".into(),
            BASE_DC.into(),
        )
    }

    /// 测试构造：wiremock 注入 base_url
    pub fn with_base_url(base_q: String, base_his: String, base_dc: String) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(UA)
            .default_headers({
                let mut headers = reqwest::header::HeaderMap::new();
                headers.insert(
                    reqwest::header::REFERER,
                    reqwest::header::HeaderValue::from_static(REFERER),
                );
                headers
            })
            .timeout(Duration::from_secs(15))
            .build()?;
        let limiter = TokenBucket::new(Duration::from_millis(200));
        Ok(Self {
            http,
            limiter,
            base_his,
            base_q,
            base_dc,
            cache: Arc::new(AnyTtlCach::new()),
        })
    }

    /// GET JSON。失败时直接报错，由轮询层 backoff 兜底（退避 1→30s 后重试下一轮）。
    async fn get_json(&self, url: &str) -> Result<Value> {
        self.limiter.acquire().await;
        let resp = self.http.get(url).send().await?;
        let text = resp.error_for_status()?.text().await?;
        if text.trim().is_empty() {
            return Err(DataError::Api(format!("接口返回空响应: {url}")));
        }
        Ok(serde_json::from_str(&text)?)
    }
}

#[derive(Clone)]
pub struct TokenBucket {
    interval: Duration,
    last: Arc<Mutex<Instant>>,
}
impl TokenBucket {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            last: Arc::new(Mutex::new(Instant::now() - interval)),
        }
    }

    pub async fn acquire(&self) {
        let mut last = self.last.lock().await;

        let wait = self.interval.saturating_sub(last.elapsed());
        tokio::time::sleep(wait).await;
        *last = Instant::now();
    }
}

/// 沪深主板 + 创业板 + 科创板 → secid；北交所/非法输入 → Err
pub fn secid(code: &str) -> Result<String> {
    let code = code.trim();
    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return Err(DataError::InvalidCode(code.into()));
    }
    match &code[..2] {
        "60" | "68" => Ok(format!("1.{code}")),
        "00" | "30" => Ok(format!("0.{code}")),
        _ => Err(DataError::InvalidCode(code.into())),
    }
}

/// 8 大指数 secid 常量（总览页顺序即展示顺序）
pub const INDEX_SECIDS: [&str; 6] = [
    "1.000001", // 上证指数
    "0.399001", // 深证成指
    "0.399006", // 创业板指
    "1.000688", // 科创50
    "1.000300", // 沪深300
    "1.000016", // 上证50
];

impl EastmoneyClient {
    pub async fn quotes(&self, codes: &[&str]) -> Result<Vec<Quote>> {
        let secids: Vec<String> = codes.iter().map(|c| secid(c)).collect::<Result<_>>()?;

        let mut out = Vec::with_capacity(secids.len());

        for batch in secids.chunks(50) {
            let url = format!(
                "{}/ulist.np/get?fltt=2&invt=2&secids={}&fields=f2,f3,f4,f5,f6,f8,f12,f13,f14,f15,f16,f17,f18,f20,f21",
                self.base_q,
                batch.join(","),
            );
            let v = self.get_json(&url).await?;
            let data = raw::take_data(&v, "ulist")?;
            out.extend(
                data["diff"]
                    .as_array()
                    .unwrap_or(&vec![])
                    .iter()
                    .map(raw::parse_quote_row),
            );
        }
        Ok(out)
    }
    pub async fn index_quotes(&self) -> Result<Vec<IndexQuote>> {
        let url = format!(
            "{}/ulist.np/get?fltt=2&secids={}&fields=f2,f3,f4,f6,f12,f13,f14",
            self.base_q,
            INDEX_SECIDS.join(","),
        );

        let v = self.get_json(&url).await?;
        let data = raw::take_data(&v, "ulist-index")?;
        let defaultrows: Vec<Value> = vec![];
        let rows = data["diff"].as_array().unwrap_or(&defaultrows);
        Ok(rows
            .iter()
            .map(|r| IndexQuote {
                code: raw::str_field(r, "f12").to_string(),
                market: raw::int_field(r, "f13").to_string(),
                name: raw::str_field(r, "f14").to_string(),
                price: raw::f64_field(r, "f2"),
                change: raw::f64_field(r, "f4"),
                change_pct: raw::f64_field(r, "f3"),
                amount: norm::yuan_to_yi(raw::f64_field(r, "f6")),
            })
            .collect())
    }

    /// 全市场快照（clist 分页拉全量 + 本地统计）
    /// 沪主板+深主板+创业板+科创板+北交所，在市约 5580 只
    /// （官方中上协 2026-09 口径 5579 家上市公司；我方为证券口径，A+B 双重上市只计 A 股证券）
    /// ⚠️ 1. fs 不能用裸 m:0+t:81 —— 会混入新三板 6700+ 僵尸品种；
    ///       北交所需用 m:0+t:81+s:2048 精确圈定（365 只，代码段 82/83/87/88/92）
    /// ⚠️ 2. 市场过滤符会附带历史退市股档案（约 350 条，简称带"退"/"PT"，f2 返 "-"），
    ///       已按 is_suspended 剔除，不参与 total 与涨跌统计
    /// ⚠️ 3. B 股（沪 m:1+t:3 / 深 m:0+t:7，共 114 条）不在统计内：官方口径含 B 公司，
    ///       但 B 股流动性趋零，涨跌家数无参考价值
    /// pz=500（web 版已验证的批量上限）：在市+停牌+退市约 5900+ 条只需 12 页；
    /// 60 页上限防死循环兼兑底。页数越多越受共享令牌桶（200ms/req）拖累
    pub async fn market_snapshot(&self) -> Result<MarketSnapshot> {
        let fs = "m:1+t:2,m:0+t:6,m:0+t:80,m:1+t:23,m:0+t:81+s:2048"; // 沪主板+深主板+创业板+科创板+北交所
        let fields = "f2,f3,f5,f6,f8,f12,f13,f14,f20,f21";
        let mut total = 0usize;
        let mut rows: Vec<Quote> = Vec::new();

        for pn in 1..=60 {
            let url = format!(
                "{}/clist/get?pn={pn}&pz=500&po=1&np=1&fltt=2&invt=2&fid=f3&fs={fs}&fields={fields}",
                self.base_q,
            );
            let v = self.get_json(&url).await?;
            let data = raw::take_data(&v, &url)?;
            total = data["total"].as_u64().unwrap_or(0) as usize;
            let page: Vec<Quote> = data["diff"]
                .as_array()
                .unwrap_or(&vec![])
                .iter()
                .map(raw::parse_quote_row)
                .collect();
            let page_len = page.len();
            rows.extend(page);
            if page_len == 0 || rows.len() >= total {
                break;
            }
        }
        tracing::debug!(total, fetched = rows.len(), "market_snapshot done");
        if rows.len() < total {
            tracing::warn!(
                fetched = rows.len(),
                total,
                "market_snapshot 分页未拉全，涨跌统计可能失真"
            );
        }

        // 停牌股与退市股档案的 f2 均返回 "-"（is_suspended），
        // 二者都不该计入在市家数与涨跌统计，统一剔除
        let active: Vec<&Quote> = rows.iter().filter(|q| !q.is_suspended).collect();

        Ok(MarketSnapshot {
            // 在市证券数（含真平盘）；停牌与退市档案不计入，保证 up+down+flat == total
            total: active.len(),
            up_count: active.iter().filter(|q| q.change_pct > 0.0).count(),
            down_count: active.iter().filter(|q| q.change_pct < 0.0).count(),
            flat_count: active.iter().filter(|q| q.change_pct == 0.0).count(),
            limit_up: active.iter().filter(|q| q.change_pct >= 9.9).count(),
            limit_down: active.iter().filter(|q| q.change_pct <= -9.9).count(),
            total_amount: rows.iter().map(|q| q.amount).sum::<f64>() / 1e4,
        })
    }

    /// 获取全市场所有代码
    pub async fn get_all_a_codes(&self) -> Result<Arc<Vec<String>>> {
        if let Some(cache_value) = self
            .cache
            .get::<Vec<String>>(cache_prefix::ALL_A_CODES)
            .await
        {
            return Ok(cache_value);
        }
        let v = self.get_json(A_SHARE_LIST_URL).await?;
        let value_data = v
            .get("list")
            .ok_or_else(|| DataError::Api(format!("data 为空")))?;
        if let Some(data) = value_data.as_array() {
            let insert_value: Vec<String> = data
                .iter()
                .map(|i| i.as_str().unwrap_or("").to_string())
                .filter(|i| !i.is_empty())
                .collect();
            let res = self
                .cache
                .insert(
                    cache_prefix::ALL_A_CODES,
                    insert_value,
                    Duration::from_hours(24),
                )
                .await;

            Ok(res)
        } else {
            return Err(DataError::Api(format!(
                "接口返回异常: {}",
                A_SHARE_LIST_URL
            )));
        }
    }

    pub async fn get_market_fund_flow(&self) -> Result<MarketFundFlow> {
        const FFLOW_FIELDS_2: &str = "f51,f52,f53,f54,f55,f56,f57,f58,f59,f60,f61,f62,f63,f64,f65";

        let url = format!(
            "{}/stock/fflow/daykline/get?lmt=0&klt=101&secid=1.000001&secid2=0.399001&fields1=f1%2Cf2%2Cf3%2Cf7&fields2={FFLOW_FIELDS_2}&ut={}",
            self.base_his, HIS_UT
        );
        let v = self.get_json(&url).await?;
        let data = raw::take_data(&v, &url)?;
        let defaultrows: Vec<Value> = vec![];
        let klines = data["klines"].as_array().unwrap_or(&defaultrows);
        raw::parse_market_fund_flow_kline(klines.last())
    }

    /// 通道当日概览（实时）：无 filter 一次拉全 4 条（全表仅 4 行），
    /// 调用方按 MutualType::is_north() 筛北向
    pub async fn northbound_summary(&self) -> Result<Vec<NorthboundSummary>> {
        if let Some(hit) = self
            .cache
            .get::<Vec<NorthboundSummary>>(cache_prefix::NORTHBOUND_SUMMARY)
            .await
        {
            return Ok((*hit).clone());
        }

        const COLUMNS: &str = "TRADE_DATE,MUTUAL_TYPE,BOARD_TYPE,MUTUAL_TYPE_NAME,\
                               FUNDS_DIRECTION,INDEX_CODE,INDEX_NAME,BOARD_CODE";
        const QUOTE_COLUMNS: &str = "status~07~BOARD_CODE,dayNetAmtIn~07~BOARD_CODE,\
                                     dayAmtRemain~07~BOARD_CODE,dayAmtThreshold~07~BOARD_CODE,\
                                     f104~07~BOARD_CODE,f105~07~BOARD_CODE,f106~07~BOARD_CODE,\
                                     f3~03~INDEX_CODE~INDEX_f3,netBuyAmt~07~BOARD_CODE";
        let url = format!(
            "{}?reportName=RPT_MUTUAL_QUOTA&columns={}&quoteColumns={}&quoteType=0\
             &sortColumns=MUTUAL_TYPE&sortTypes=1&pageSize=2000&source=WEB&client=WEB",
            self.base_dc, COLUMNS, QUOTE_COLUMNS
        );
        let v = self.get_json(&url).await?;
        let rows: Vec<NorthboundSummary> = raw::take_result_rows(&v, "northbound_summary")?
            .iter()
            .filter_map(|r| raw::parse_quota_row(r))
            .collect();
        self.cache
            .insert(
                cache_prefix::NORTHBOUND_SUMMARY,
                rows.clone(),
                Duration::from_secs(5),
            )
            .await;
        Ok(rows)
    }

    pub async fn northbound_history(
        &self,
        channel: MutualType,
        days: usize,
    ) -> Result<Vec<NorthboundDaily>> {
        let key = format!("{}:{}", cache_prefix::NORTHBOUND_HISTORY, channel.code());
        if let Some(hit) = self.cache.get::<Vec<NorthboundDaily>>(&key).await {
            return Ok((*hit).clone());
        }
        let url = format!(
            "{}?reportName=RPT_MUTUAL_DEAL_HISTORY&columns=ALL&source=WEB&client=WEB\
             &filter=%28MUTUAL_TYPE%3D%22{}%22%29&pageSize={}&pageNumber=1\
             &sortColumns=TRADE_DATE&sortTypes=-1",
            self.base_dc,
            channel.code(),
            days.clamp(1, 2000),
        );

        let v = self.get_json(&url).await?;
        let rows: Vec<NorthboundDaily> = raw::take_result_rows(&v, "northbound-history")?
            .iter()
            .filter_map(|r| raw::parse_deal_row(r))
            .collect();
        self.cache
            .insert(&key, rows.clone(), Duration::from_secs(30 * 60))
            .await;
        Ok(rows)
    }

    pub async fn get_stock_industry_board(&self) -> Result<Vec<StockBoard>> {
        let url = format!(
            "{}/clist/get?po=1&np=1&ut={}&fltt=2&invt=2&fid=f3&fs=m:90+t:2+f:!50&fields=f1,f2,f3,f4,f5,f6,f7,f8,f9,f10,f12,f13,f14,f15,f16,f17,f18,f20,f21,f23,f24,f25,f26,f22,f33,f11,f62,f128,f136,f115,f152,f124,f107,f104,f105,f140,f141,f207,f208,f209,f222&pn=1&pz=100",
            self.base_q, HIS_UT
        );
        let v = self.get_json(&url).await?;
        let data = raw::take_data(&v, "clist/get")?;
        let mut out = Vec::with_capacity(500);

        out.extend(
            data["diff"]
                .as_array()
                .unwrap_or(&vec![])
                .iter()
                .enumerate()
                .map(|(i, row)| raw::parse_stock_board_row(row, i + 1, BoardsType::INDUSTRY)),
        );
        Ok(out)
    }

    pub async fn get_stock_concept_board(&self) -> Result<Vec<StockBoard>> {
        let url = format!(
            "{}/clist/get?po=1&np=1&ut={}&fltt=2&invt=2&fid=f3&fs=m:90+t:3+f:!50&fields=f1,f2,f3,f4,f5,f6,f7,f8,f9,f10,f12,f13,f14,f15,f16,f17,f18,f20,f21,f23,f24,f25,f26,f22,f33,f11,f62,f128,f136,f115,f152,f124,f107,f104,f105,f140,f141,f207,f208,f209,f222&pn=1&pz=100",
            self.base_q, HIS_UT
        );
        let v = self.get_json(&url).await?;
        let data = raw::take_data(&v, "clist/get")?;
        let mut out = Vec::with_capacity(500);
        out.extend(
            data["diff"]
                .as_array()
                .unwrap_or(&vec![])
                .iter()
                .enumerate()
                .map(|(i, row)| raw::parse_stock_board_row(row, i + 1, BoardsType::CONCEPT)),
        );
        Ok(out)
    }

    /// 详情页快照（ulist.np，单 secid，指数/个股通用）。
    /// ⚠️ secid 必须是完整形态：由入口侧携带（指数来自 f13.f12 拼接/查表兜底，§4.4.2 ②）；
    /// 指数严禁走 secid() 规则函数（000001 会映射成平安银行 0.000001）；
    /// 个股经 secid() 规则函数是安全的（§4.10.1）
    pub async fn quote_detail(&self, secid: &str) -> Result<DetailQuote> {
        let url = format!(
            "{}/ulist.np/get?fltt=2&invt=2&secids={secid}\
             &fields=f2,f3,f4,f5,f6,f8,f9,f12,f14,f15,f16,f17,f18,f20,f21,f23",
            self.base_q,
        );
        let v = self.get_json(&url).await?;
        let data = raw::take_data(&v, "ulist-quote-detail")?;
        let default_arr = vec![];
        let rows = data["diff"].as_array().unwrap_or(&default_arr);
        rows.first()
            .map(raw::parse_quote_detail_row)
            .ok_or_else(|| DataError::Api(format!("quote_detail 空数据：{secid}")))
    }

    /// 当日分时（trends2，ndays 固定 1；指数/个股通用，f51-f58 字段契约一致；
    /// 接口契约见 01 §1.5.4，2026-10-23 实测）
    pub async fn quote_timeline(&self, secid: &str) -> Result<TimeLine> {
        let url = format!(
            "{}/stock/trends2/get?secid={secid}&fields1=f1,f2,f3,f7,f8\
             &fields2=f51,f52,f53,f54,f55,f56,f57,f58&iscr=0&ndays=1",
            self.base_his,
        );
        let v = self.get_json(&url).await?;
        let data = raw::take_data(&v, "trends2-quote")?;
        let default_arr = vec![];

        let trends = data["trends"].as_array().unwrap_or(&default_arr);

        Ok(TimeLine {
            code: raw::str_field(data, "code").to_string(),
            pre_close: raw::f64_field(data, "preClose"),
            points: trends
                .iter()
                .filter_map(|l| l.as_str())
                .filter_map(raw::parse_timeline_line)
                .collect(),
        })
    }
}

// Copy：无字段 marker 枚举；bridge 的轮询工厂闭包（Fn）每轮要把值复制进 async move 块，
// 非 Copy 会因 move 耗尽闭包捕获导致 E0507
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum BoardsType {
    INDUSTRY,
    CONCEPT,
}
impl ToString for BoardsType {
    fn to_string(&self) -> String {
        match self {
            BoardsType::CONCEPT => "概念板块".to_string(),
            BoardsType::INDUSTRY => "行业板块".to_string(),
        }
    }
}
impl EastmoneyClient {
    pub async fn get_board_list(&self, get_type: BoardsType) -> Result<Vec<StockBoard>> {
        let is_concept = get_type == BoardsType::CONCEPT;
        let (fid, fields, fs) = if is_concept {
            (
                "f12",
                "f2,f3,f4,f8,f12,f14,f15,f16,f17,f18,f20,f21,f24,f25,f22,f33,f11,f62,f128,f124,f107,f104,f105,f136",
                "m:90 t:3 f:!50",
            )
        } else {
            (
                "f3",
                "f1,f2,f3,f4,f5,f6,f7,f8,f9,f10,f12,f13,f14,f15,f16,f17,f18,f20,f21,f23,f24,f25,f26,f22,f33,f11,f62,f128,f136,f115,f152,f124,f107,f104,f105,f140,f141,f207,f208,f209,f222",
                "m:90 t:2 f:!50",
            )
        };
        let mut params = vec![
            ("po", "1"),
            ("np", "1"),
            ("ut", "bd1d9ddb04089700cf9c27f6f7426281"),
            ("fltt", "2"),
            ("invt", "2"),
            ("fid", fid),
            ("fs", fs),
            ("pn", "1"),
            ("pz", "500"),
            ("fields", fields),
        ];
        let url = Url::parse_with_params(EM_BOARD_LIST_URL, &params)
            .expect("")
            .to_string();
        params[1] = ("1", "2");

        let v = self.get_json(&url).await?;
        let first = raw::take_data(&v, "clist/get")?;
        let total = raw::int_field(first, "total");

        let mut allData = Vec::with_capacity(total as usize);
        allData.extend(
            first["diff"]
                .as_array()
                .unwrap_or(&vec![])
                .iter()
                .enumerate()
                .map(|(i, row)| raw::parse_stock_board_row(row, i + 1, get_type)),
        );
        Ok(allData)
    }

    pub async fn get_board_kline(
        &self,
        board_code: &str,
        period: KlinePeriod,
    ) -> Result<Vec<Kline>> {
        // let period =period.to_string();
        let adjust = "";
        let start_date = "19700101";
        let end_date = "20500101";
        let secid = format!("90.{}", board_code);
        let klt = period.get_period_code();
        let mut params = vec![
            ("secid", secid.as_ref()),
            ("fields1", "f1,f2,f3,f4,f5,f6"),
            ("fields2", "f51,f52,f53,f54,f55,f56,f57,f58,f59,f60,f61"),
            ("klt", klt.as_ref()),
            ("fqt", "0"),
            ("beg", start_date),
            ("end", end_date),
            ("smplmt", "10000"),
            ("lmt", "1000000"),
        ];

        let url = Url::parse_with_params(EM_BOARD_KLINE_URL, &params)
            .expect("")
            .to_string();
        let v = self.get_json(&url).await?;
        let data = raw::take_data(&v, "kline/get")?;
        let name = raw::str_field(&v, "name");
        let code = raw::str_field(&v, "code");
        let rows = data["klines"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        let kline_list = rows
            .iter()
            .filter_map(|row| match raw::parse_em_kline_csv(row) {
                Ok(k) => Some(k),
                Err(e) => {
                    tracing::warn!(error = %e, "skip malformed kline row");
                    None
                }
            })
            .collect();
        Ok(kline_list)
    }
}

pub enum KlinePeriod {
    DAILY,
    WEEKLY,
    MONTHLY,
}
impl KlinePeriod {
    fn get_period_code(&self) -> String {
        match self {
            Self::DAILY => format!("101"),
            Self::WEEKLY => format!("102"),
            Self::MONTHLY => format!("103"),
        }
    }
}
impl ToString for KlinePeriod {
    fn to_string(&self) -> String {
        match self {
            Self::DAILY => format!("daily"),
            Self::WEEKLY => format!("weekly"),
            Self::MONTHLY => format!("monthly"),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_board_list() {
        let client = EastmoneyClient::new().unwrap();
        let get_type = BoardsType::INDUSTRY;
        // let get_type = BoardsType::CONCEPT;
        let is_concept = get_type == BoardsType::CONCEPT;

        let (fid, fields, fs) = if is_concept {
            (
                "f12",
                "f2,f3,f4,f8,f12,f14,f15,f16,f17,f18,f20,f21,f24,f25,f22,f33,f11,f62,f128,f124,f107,f104,f105,f136",
                "m:90 t:3 f:!50",
            )
        } else {
            (
                "f3",
                "f1,f2,f3,f4,f5,f6,f7,f8,f9,f10,f12,f13,f14,f15,f16,f17,f18,f20,f21,f23,f24,f25,f26,f22,f33,f11,f62,f128,f136,f115,f152,f124,f107,f104,f105,f140,f141,f207,f208,f209,f222",
                "m:90 t:2 f:!50",
            )
        };
        let url = Url::parse_with_params(
            EM_BOARD_LIST_URL,
            &[
                ("po", "1"),
                ("np", "1"),
                ("ut", "bd1d9ddb04089700cf9c27f6f7426281"),
                ("fltt", "2"),
                ("invt", "2"),
                ("fid", fid),
                ("fs", fs),
                ("pn", "1"),
                ("pz", "1"),
                ("fields", fields),
            ],
        )
        .expect("")
        .to_string();

        let v = client.get_json(&url).await.unwrap();
        let data = raw::take_data(&v, "clist/get").unwrap();

        println!("get_board_list {:?}", data);
    }

    #[tokio::test]
    async fn test_board_kline() {
        let client = EastmoneyClient::new().unwrap();
        let board_code = "BK1448".to_string();
        let period = KlinePeriod::DAILY;
        let data = client.get_board_kline(&board_code, period).await.unwrap();
        println!("{:?}", data);
    }
}
