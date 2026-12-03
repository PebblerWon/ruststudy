use serde::{Deserialize, Serialize};

/**
 * 标准化的搜索结果资产分类
 * - 由 `SearchResult.type` 原始字符串归一化得到
 * - 用于跨数据源做统一的资产类型判断
 */
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SearchResultType {
    Stock,
    Index,
    Fund,
    Bond,
    Futures,
    Option,
    Other,
}

/**
 * 搜索结果
 *
 * @remarks
 * `type` 字段保留上游原始资产类型字符串（如 `'GP-A'`、`'ZS'`、`'KJ'` 等），
 * 以保持向后兼容；如需基于统一分类做判断，请使用 `category`。
 */

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    /** 股票代码（完整，如 `sh600519`） */
    pub code: String,
    /** 名称 */
    pub name: String,
    /** 市场标识，如 `sh` / `sz` / `hk` / `us` */
    pub market: String,
    /** 上游原始资产类型字符串，如 `'GP-A'` / `'ZS'` / `'KJ'` */
    pub result_type: String,
    /**
     * 标准化后的资产分类（在原始 `type` 基础上做归一化）
     * - 不影响 `type` 原值，可放心用于 `switch` 等场景
     */
    pub category: Option<SearchResultType>,
}
