//! 应用层数据模型仓库：存放跨模块共享的数据模型。
//!
//! 边界规则（判据：谁引用 / 谁修改 / 与谁同进退）：
//! - 进这里：≥2 个模块引用的模型（bridge 聚合产出、跨页面消费的类型）；
//! - 不进：单 panel 私有的派生结构（如 overview_panel 的 IndexSnapshot，
//!   留在唯一使用处局部性最强）、gpui 视图状态（Entity 字段、theme）、
//!   stock-data 侧接口模型（由 stock-data crate 自管）。

/// 北上成交聚合（bridge 聚合产出：沪深两所最新一日 deal_amt 之和，UI 侧只消费）。
pub struct NorthDeal {
    pub total_wan: f64,          // 沪+深 deal_amt 之和（万元）
    pub date: chrono::NaiveDate, // 最新行日期（T-1）
}
