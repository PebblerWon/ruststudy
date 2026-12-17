use crate::common::error::{DataError, Result as DataErrorResult};
use crate::common::models::*;
use crate::data::eastmoney::BoardsType;
use crate::data::normalize as norm;
use chrono::{FixedOffset, NaiveDate, NaiveDateTime, TimeZone};
use serde::Deserialize;
use serde_json::Value;

const SHANGHAI: FixedOffset = FixedOffset::east_opt(8 * 3600).unwrap();

/// 通用响应壳：{"rc":0,"data":{...}}，data 可能为 null

pub fn take_data<'a>(v: &'a Value, api: &str) -> DataErrorResult<&'a Value> {
    v.get("data")
        .filter(|d| !d.is_null())
        .ok_or_else(|| DataError::Api(format!("{api}: data 为空")))
}

/// datacenter 壳：{version, result:{pages, data:[...], count}, success, message, code}
/// ⚠️ 与 push2 的 {rc, data} 是两套壳，take_data() 不适用
pub fn take_result_rows<'a>(v: &'a Value, api: &str) -> DataErrorResult<Vec<&'a Value>> {
    let a = v.get("success");
    let success = a.and_then(|s| s.as_bool()).unwrap_or(false);
    if !success {
        return Err(DataError::Api(format!(
            "{api}: success=false, message={}",
            str_field(v, "message")
        )));
    }
    let arr = v
        .pointer("/result/data")
        .and_then(|d| d.as_array())
        .ok_or_else(|| DataError::Api(format!("{api}: result.data 缺失")))?;
    Ok(arr.iter().collect())
}

/// 可缺失数值：null / 缺失 / 非数 → None
/// （与 f64_field 的"归 0"严格区分：专用于停披露字段，保住 null 语义）
pub fn f64_field_opt(v: &Value, key: &str) -> Option<f64> {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.parse::<f64>().ok(),
        _ => None,
    }
}

/// 提取数值字段：Number 直接取；String 尝试 parse（"-" 等失败归 0）；null 归 0
pub fn f64_field(v: &Value, key: &str) -> f64 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// 提取数值字段：Number 直接取；String 尝试 parse（"-" 等失败归 0）；null 归 0
pub fn opt_f64_field(v: &Value, key: &str) -> Option<f64> {
    v[key].as_f64()
}
/// datacenter 日期 "2026-11-09 00:00:00" → NaiveDate（截前 10 位）
pub fn dc_date(v: &Value, key: &str) -> Option<chrono::NaiveDate> {
    str_field(v, key)
        .get(..10)
        .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
}

/// 是否为 "-"（停牌占位），用于打 is_suspended 标
pub fn is_dash(v: &Value, key: &str) -> bool {
    match v.get(key) {
        Some(Value::String(s)) => s == "-",
        _ => false,
    }
}

pub fn str_field<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

pub fn int_field(v: &Value, key: &str) -> i64 {
    f64_field(v, key) as i64
}

fn f64_or_zero<'de, D>(d: D) -> Result<f64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(match Value::deserialize(d)? {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.parse().unwrap_or(0.0),
        _ => 0.0,
    })
}

/// {"rc":0,"data":{"total":3488,"diff":[{"f2":3.03,"f3":10.18,"f5":505496,"f6":152967019.1,"f8":6.77, "f12":"002535","f13":0,"f14":"林州重机","f15":3.03,"f16":3.0,"f17":3.01,"f18":2.75,"f20":2429099714,"f21":2261402731}]}}

pub fn parse_quote_row(row: &Value) -> Quote {
    let suspended = is_dash(row, "f2");

    Quote {
        code: str_field(row, "f12").to_string(),
        name: str_field(row, "f14").to_string(),
        market: int_field(row, "f13") as u8,
        price: f64_field(row, "f2"),
        change: f64_field(row, "f4"),
        change_pct: f64_field(row, "f3"),
        volume: f64_field(row, "f5"),                    // 手
        amount: norm::yuan_to_wan(f64_field(row, "f6")), // 元 → 万元
        turnover_rate: f64_field(row, "f8"),
        open: f64_field(row, "f17"),
        high: f64_field(row, "f15"),
        low: f64_field(row, "f16"),
        pre_close: f64_field(row, "f18"),
        total_mv: norm::yuan_to_yi(f64_field(row, "f20")),
        circ_mv: norm::yuan_to_yi(f64_field(row, "f21")),
        is_suspended: suspended,
    }
}

/// 解析一行 kline CSV：
/// "2024-01-02,1685.00,1685.90,1698.00,1670.11,30726,5172858000.00,1.72,-0.33,-5.62,0.24"
/// 顺序（fields2）：f51 时间, f52 开, f53 收, f54 高, f55 低, f56 量(手), f57 额(元),
///                 f58 振幅, f59 涨跌幅, f60 涨跌额, f61 换手率
/// ⚠️ 收盘价在开盘价之后、最高价之前——不是 开/高/收/低！
pub fn parse_kline_line(line: &str, interval: Interval) -> DataErrorResult<Kline> {
    let p: Vec<&str> = line.split(',').collect();
    if p.len() < 7 {
        return Err(DataError::Api(format!("kline 字段数不足: {line}")));
    }
    // 时间解析：日线 "YYYY-MM-DD"（补 09:30 开盘），分钟线 "YYYY-MM-DD HH:MM"
    let (open_dt, close_dt) = if interval.minutes() > 0 {
        let t = NaiveDateTime::parse_from_str(p[0], "%Y-%m-%d %H:%M")
            .map_err(|e| DataError::Api(format!("时间解析失败 {line}: {e}")))?;

        let c = t + chrono::Duration::minutes(interval.minutes());
        (NaiveDateTime::from(t), NaiveDateTime::from(c))
    } else {
        // 日线
        let d = NaiveDate::parse_from_str(p[0], "%Y-%m-%d %H:%M")
            .map_err(|e| DataError::Api(format!("时间解析失败 {line}: {e}")))?;

        let open = d
            .and_hms_opt(9, 30, 0)
            .ok_or_else(|| DataError::Api(format!("无效日期 {line}")))?;
        let close = d
            .and_hms_opt(15, 0, 0)
            .ok_or_else(|| DataError::Api(format!("无效日期 {line}")))?;
        (open, close)
    };

    let open = p[1].parse().unwrap_or(0.0);
    let close = p[2].parse().unwrap_or(0.0);
    let high: f64 = p[3].parse().unwrap_or(0.0);
    let low: f64 = p[4].parse().unwrap_or(0.0);

    Ok(Kline {
        open_time: SHANGHAI
            .from_local_datetime(&open_dt)
            .unwrap()
            .timestamp_millis(),
        open,
        high,
        low,
        close,
        volume: p[5].parse::<f64>().unwrap_or(0.0) * 100.0, // 手 → 股
        close_time: SHANGHAI
            .from_local_datetime(&close_dt)
            .unwrap()
            .timestamp_millis(),
        quote_volume: p[6].parse().unwrap_or(0.0), // 元
        trades_count: 0,                           // 东财无此字段
        is_closed: true,
    })
}

pub fn mark_last_bar_open(klines: &mut [Kline], now_ms: i64) {
    if let Some(last) = klines.last_mut() {
        if now_ms < last.close_time {
            last.is_closed = false;
        }
    }
}
/**
 * 通用 K 线 CSV 解析器
 */
pub fn parse_em_kline_csv(row: &Value) -> DataErrorResult<Kline> {
    let line = row.as_str().unwrap_or("");
    let res = parse_kline_line(line, Interval::D1);
    res
}

/// 一行分时 CSV："2026-10-23 09:31,1311.50,1321.00,1323.65,1310.00,986,129903055.00,1314.441"
/// 顺序（fields2）：f51 时间, f52 开, f53 现价, f54 高, f55 低, f56 量(手), f57 额(元), f58 均价
pub fn parse_timeline_line(line: &str) -> Option<TimelinePoint> {
    let p: Vec<&str> = line.split(',').collect();
    if p.len() < 8 {
        return None;
    }
    Some(TimelinePoint {
        time: p[0].split(' ').nth(1)?.to_string(),
        price: p[2].parse().ok()?,
        avg_price: p[7].parse().ok()?,
        volume: p[5].parse().unwrap_or(0.0),
        amount: norm::yuan_to_wan(p[6].parse().unwrap_or(0.0)),
    })
}

/// 2026-11-10,17267200000.0,-5156052992.0,-12111134720.0,5101621248.0,12165578752.0,1.15,-0.34,-0.80,0.34,0.81,3663.72,0.08,11241.54,0.86
pub fn parse_market_fund_flow_kline(row_o: Option<&Value>) -> DataErrorResult<MarketFundFlow> {
    if let Some(row) = row_o {
        let arr: Vec<&str> = row.as_str().unwrap_or("").split(",").collect();
        Ok(MarketFundFlow {
            date: arr[0].to_string(),
            main_net_inflow: arr[1].parse().unwrap_or(0.0),
            small_net_inflow: arr[2].parse().unwrap_or(0.0),
            medium_net_inflow: arr[3].parse().unwrap_or(0.0),
            large_net_inflow: arr[4].parse().unwrap_or(0.0),
            super_large_net_inflow: arr[5].parse().unwrap_or(0.0),
            main_net_inflow_percent: arr[6].parse().unwrap_or(0.0),
            small_net_inflow_percent: arr[7].parse().unwrap_or(0.0),
            medium_net_inflow_percent: arr[8].parse().unwrap_or(0.0),
            large_net_inflow_percent: arr[9].parse().unwrap_or(0.0),
            super_large_net_inflow_percent: arr[10].parse().unwrap_or(0.0),
            sh_close: arr[11].parse().unwrap_or(0.0),
            sh_change_percent: arr[12].parse().unwrap_or(0.0),
            sz_close: arr[13].parse().unwrap_or(0.0),
            sz_change_percent: arr[14].parse().unwrap_or(0.0),
        })
    } else {
        return Err(DataError::Api(
            "parse_market_fund_flow_kline 数据为空".to_string(),
        ));
    }
}

pub fn parse_quota_row(row: &Value) -> Option<NorthboundSummary> {
    let channel = MutualType::from_code(str_field(row, "MUTUAL_TYPE"))?;
    Some(NorthboundSummary {
        channel,
        // 实测多个字符串字段带前导空格，统一 trim
        name: str_field(row, "MUTUAL_TYPE_NAME").trim().to_string(),
        direction: str_field(row, "FUNDS_DIRECTION").trim().to_string(),
        board: str_field(row, "BOARD_TYPE").to_string(),
        up_count: f64_field(row, "f104") as u32,
        down_count: f64_field(row, "f105") as u32,
        flat_count: f64_field(row, "f106") as u32,
        net_buy_amt: f64_field(row, "netBuyAmt"), // 北向 0.0 占位，语义由调用方判定
        remain_amt: f64_field(row, "dayAmtRemain"),
        index_code: str_field(row, "INDEX_CODE").trim().to_string(),
        index_name: str_field(row, "INDEX_NAME").trim().to_string(),
        index_change_pct: f64_field(row, "INDEX_f3"),
        trade_date: dc_date(row, "TRADE_DATE")?,
    })
}

pub fn parse_deal_row(row: &Value) -> Option<NorthboundDaily> {
    let channel = MutualType::from_code(str_field(row, "MUTUAL_TYPE"))?;
    Some(NorthboundDaily {
        channel,
        date: dc_date(row, "TRADE_DATE")?,
        deal_amt: f64_field(row, "DEAL_AMT"),
        deal_num: f64_field(row, "DEAL_NUM") as u64,
        net_deal_amt: f64_field_opt(row, "NET_DEAL_AMT"),
        fund_inflow: f64_field_opt(row, "FUND_INFLOW"),
        buy_amt: f64_field_opt(row, "BUY_AMT"),
        sell_amt: f64_field_opt(row, "SELL_AMT"),
        quota_balance: f64_field_opt(row, "QUOTA_BALANCE"),
        hold_market_cap: f64_field_opt(row, "HOLD_MARKET_CAP"), // 元
        lead_stock_code: str_field(row, "LEAD_STOCKS_CODE").trim().to_string(),
        lead_stock_name: str_field(row, "LEAD_STOCKS_NAME").trim().to_string(),
        lead_stock_pct: f64_field(row, "LS_CHANGE_RATE"),
        index_close: f64_field(row, "INDEX_CLOSE_PRICE"),
        index_change_pct: f64_field(row, "INDEX_CHANGE_RATE"),
    })
}

pub fn parse_stock_board_row(row: &Value, rank: usize, board_type: BoardsType) -> StockBoard {
    StockBoard {
        rank: rank,
        name: str_field(row, "f14").trim().to_string(),
        code: str_field(row, "f12").trim().to_string(),
        price: f64_field(row, "f2"),
        change_percent: f64_field(row, "f3"),
        change: f64_field(row, "f4"),
        total_market_cap: f64_field(row, "f20"),
        turnover_rate: f64_field(row, "f8"),
        rise_count: f64_field(row, "f104") as u32,
        fall_count: f64_field(row, "f105") as u32,
        leading_stock: str_field(row, "f128").trim().to_string(),
        leading_stock_change_percent: f64_field(row, "f136"),
        board_type: board_type.to_string(),
    }
}

pub fn parse_quote_detail_row(row: &Value) -> DetailQuote {
    DetailQuote {
        code: str_field(row, "f12").to_string(),
        name: str_field(row, "f14").to_string(),
        price: f64_field(row, "f2"),
        change: f64_field(row, "f4"),
        change_pct: f64_field(row, "f3"),
        open: f64_field(row, "f17"),
        high: f64_field(row, "f15"),
        low: f64_field(row, "f16"),
        pre_close: f64_field(row, "f18"),
        amount: norm::yuan_to_yi(f64_field(row, "f6")), // 元 → 亿元
        volume: norm::shou_to_wanshou(f64_field(row, "f5")), // 手 → 万手
        // 个股扩展："-" → None（指数）；数值 → Some（个股）
        turnover_rate: opt_f64_field(row, "f8"),
        pe: opt_f64_field(row, "f9"),
        pb: opt_f64_field(row, "f23"),
        total_mv: opt_f64_field(row, "f20").map(norm::yuan_to_yi), // 元 → 亿元
        circ_mv: opt_f64_field(row, "f21").map(norm::yuan_to_yi),
    }
}
