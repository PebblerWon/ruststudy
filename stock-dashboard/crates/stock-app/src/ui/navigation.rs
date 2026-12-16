use stock_data::{
    StockBoard,
    common::types::{SearchResult, SearchResultType},
};

/// 导航目标值对象：应用级共享类型，壳（app.rs）与各页面（panel）共同引用。
/// 定义在此处而非 app.rs，避免"页面反向依赖壳"的层级倒挂；
/// 全局状态容器 StockAppState 见 state.rs（值对象与状态容器分家）。
#[derive(Clone, PartialEq, Debug)]
pub enum DetailTarget {
    Index {
        secid: String, // 完整 secid："1.000001"——经 index_secid() 查表获得
        code: String,  // 展示用 "000001"
        name: String,  // 展示用 "上证指数"
    },
    Stock {
        secid: String, // 完整 secid："0.600519"——经 secid() 规则函数或 f13.f12 拼接
        code: String,
        name: String,
    },
    Board(StockBoard),
}

impl DetailTarget {
    pub fn secid(&self) -> &str {
        match self {
            Self::Index { secid, .. } | Self::Stock { secid, .. } => secid,
            Self::Board { .. } => "",
        }
    }

    pub fn code(&self) -> &str {
        match self {
            Self::Index { code, .. } | Self::Stock { code, .. } => code,
            Self::Board(t) => &t.code,
        }
    }
    pub fn name(&self) -> &str {
        match self {
            Self::Index { name, .. } | Self::Stock { name, .. } => name,
            Self::Board(t) => &t.name,
        }
    }

    pub fn from_search(r: &SearchResult) -> Option<Self> {
        let market_no = match r.market.as_str() {
            "sh" => "1",
            "sz" | "bj" => "0",
            _ => return None,
        };
        let code = r.code.strip_prefix(r.market.as_str())?;
        let secid = format!("{market_no}.{code}");
        match r.category {
            Some(SearchResultType::Stock) => Some(Self::Stock {
                secid,
                code: code.to_string(),
                name: r.name.clone(),
            }),
            Some(SearchResultType::Index) => Some(Self::Index {
                secid,
                code: code.to_string(),
                name: r.name.clone(),
            }),
            _ => None,
        }
    }
}
