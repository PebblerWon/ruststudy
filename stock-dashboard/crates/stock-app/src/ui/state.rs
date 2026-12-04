use crate::ui::navigation::DetailTarget;

/// 壳层全局状态容器：被 cx.new 包装为 Entity，壳（app.rs）observe 它，
/// 各页面（panel）写入它。凡是"跨页面的应用状态"都加在这里；
/// 导航目标的"值定义"见 navigation.rs——值对象与状态容器分家，
/// 避免本模块随全局字段膨胀、navigation.rs 名不副实。
pub struct StockAppState {
    pub active_detail: Option<DetailTarget>,
}

impl StockAppState {
    pub fn new() -> Self {
        Self {
            active_detail: None,
        }
    }
}
