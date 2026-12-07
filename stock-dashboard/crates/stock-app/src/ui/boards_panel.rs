use std::sync::Arc;

use crate::bridge::{self, DataBridge};
use crate::ui::polling_util;
use crate::ui::theme::{AppThemePalette, theme_palette};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};

use gpui_kit::{
    base::{h_flex, v_flex},
    *,
};

use gpui_kit::component::IconName;
use gpui_kit::component::tab::{Tab, TabBar};
use stock_data::{PollingHandle, StockBoard, data::eastmoney::BoardsType};

pub struct BoardsPanel {
    _bridge: Arc<DataBridge>,
    active_index: usize,
    // 接口轮询句柄
    polling_handle: Vec<PollingHandle>,
    industry_boards: Vec<StockBoard>,
    concept_boards: Vec<StockBoard>,
}
impl BoardsPanel {
    pub fn new(bridge: Arc<DataBridge>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // 表格状态只创建一次；数据更新走 delegate_mut，滚动位置才不会丢

        let handel1 = polling_util::spawn_polling_loop(
            bridge.clone(),
            cx,
            |bridge, tx| bridge.start_polling_boards_list(BoardsType::INDUSTRY, tx),
            |s, data, cx| {
                s.industry_boards = data;
            },
        );

        let handel2 = polling_util::spawn_polling_loop(
            bridge.clone(),
            cx,
            |bridge, tx| bridge.start_polling_boards_list(BoardsType::CONCEPT, tx),
            |s, data, cx| {
                s.concept_boards = data;
            },
        );
        Self {
            _bridge: bridge.clone(),
            polling_handle: vec![handel1, handel2],
            active_index: 0,
            industry_boards: vec![],
            concept_boards: vec![],
        }
    }
    fn handle_tab_change(&mut self, active_idx: &usize, _: &mut Window, cx: &mut Context<Self>) {
        self.active_index = *active_idx;
        cx.notify();
    }

    fn render_board_card(&self, item: &StockBoard, _: &mut Window, cx: &mut Context<Self>) -> Div {
        let theme = AppThemePalette::for_appearance(cx.theme().is_dark());

        div()
            .p_3()
            .rounded_xl()
            .border_1()
            .border_color(theme.border_secondary)
            .bg(theme.bg_secondary)
            .child("a")
    }
}
impl Render for BoardsPanel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = AppThemePalette::for_appearance(cx.theme().is_dark());
        // grid_rows(1) 把行高钉死为容器高度（minmax(0,1fr)）：不定义行高时 grid
        // 行高由内容撑开，标题 + 全高表格会把面板顶溢出。列内改 v_flex 纵向分配，
        // 标题不收缩，表格 flex_1 吃掉剩余高度，数据再多也只在表格内部滚动。
        let empty_arr: Vec<StockBoard> = Vec::new();
        let list = match self.active_index {
            0 => &self.concept_boards,
            1 => &self.industry_boards,
            _ => &empty_arr,
        };
        div().h_full().children(vec![
            div().child(
                TabBar::new("segmented-tabs")
                    .outline()
                    .selected_index(self.active_index)
                    .on_click(cx.listener(Self::handle_tab_change))
                    .child(Tab::new().label("行业板块").prefix(IconName::Building2))
                    .child(Tab::new().label("概念板块").prefix(IconName::Bot)),
            ),
            div()
                .h_full()
                .grid()
                .grid_cols(4)
                .gap_3()
                .p_3()
                .rounded_md()
                .bg(theme.bg_secondary)
                .border_1()
                .border_color(theme.border_primary)
                .children(list.into_iter().map(|i| self.render_board_card(i, w, cx))),
        ])
    }
}
