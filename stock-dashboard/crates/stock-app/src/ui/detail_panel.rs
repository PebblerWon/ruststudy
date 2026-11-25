use std::sync::Arc;

use gpui_kit::*;
use stock_data::PollingHandle;

use crate::{
    bridge::DataBridge,
    ui::app::{DetailTarget, StockAppState},
};

/// 分时图固定槽位：09:30-11:30 共 121 点 + 13:00-15:00 共 121 点
const TIMELINE_SLOTS: usize = 242;

pub struct DetailPanel {
    target: DetailTarget,
    app_stae: Entity<StockAppState>,
    _bridge: Arc<DataBridge>,
    polling_handle: Vec<PollingHandle>,
    // detail: Option<Detail>
}

impl Render for DetailPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().child(format!("detail of : {}", self.target.name().clone()))
    }
}

impl DetailPanel {
    pub fn new(
        bridge: Arc<DataBridge>,
        target: DetailTarget,
        app_state: Entity<StockAppState>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            target,
            app_stae: app_state.clone(),
            _bridge: bridge,
            polling_handle: vec![],
        }
    }
    pub fn stop_polling(&self) {}

    pub fn target(&self) -> &DetailTarget {
        &self.target
    }
}
