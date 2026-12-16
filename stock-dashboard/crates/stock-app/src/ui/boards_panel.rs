use std::sync::Arc;

use crate::bridge::{self, DataBridge};
use crate::ui::navigation::DetailTarget;
use crate::ui::polling_util;
use crate::ui::state::StockAppState;
use crate::ui::theme::{AppThemePalette, theme_palette};
use crate::utils::format::format_wan_yi;
use gpui_kit::component::marker::{Marker, MarkerContent, MarkerVariant};
use gpui_kit::component::scroll::ScrollableElement;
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

    app_state: Entity<StockAppState>,
}
impl BoardsPanel {
    pub fn new(
        bridge: Arc<DataBridge>,
        app_state: Entity<StockAppState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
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
            app_state,
        }
    }
    fn handle_tab_change(&mut self, active_idx: &usize, _: &mut Window, cx: &mut Context<Self>) {
        self.active_index = *active_idx;
        cx.notify();
    }

    fn render_board_card(
        &self,
        item: &StockBoard,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = AppThemePalette::for_appearance(cx.theme().is_dark());

        let (rank_bg, rank_color) = match item.rank > 3 {
            true => (theme.bg_tertiary, theme.text_tertiary),
            false => (theme.color_accent_bg, theme.color_accent),
        };
        let text_color = match item.change_percent >= 0.0 {
            true => theme.color_rise,
            false => theme.color_fall,
        };
        let leading_stock_color = match item.leading_stock_change_percent >= 0.0 {
            true => theme.color_rise,
            false => theme.color_fall,
        };
        let target_item = item.clone();
        v_flex()
            .id(item.code.clone())
            .p_3()
            .rounded_xl()
            .border_1()
            .border_color(theme.border_primary)
            .bg(theme.bg_secondary)
            .w_full()
            .text_xs()
            .gap_1()
            .hover(|style| style.border_color(theme.border_focus))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .rounded_sm()
                            .text_center()
                            .w_6()
                            .h_6()
                            .line_height(px(24.0))
                            .bg(rank_bg)
                            .text_color(rank_color)
                            .child(item.rank.to_string()),
                    )
                    .child(item.name.clone()),
            )
            .child(
                div()
                    .text_lg()
                    .text_color(text_color)
                    .child(format!("{:+.2}%", item.change_percent)),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        v_flex()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_tertiary)
                                    .child("总市值"),
                            )
                            .child(div().text_xs().child(format_wan_yi(item.total_market_cap))),
                    )
                    .child(
                        v_flex()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_tertiary)
                                    .child("换手率"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .child(format!("{:+.2}%", item.turnover_rate)),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_color(theme.color_rise)
                            .child(format!("{} 涨", item.rise_count)),
                    )
                    .child(
                        div()
                            .text_color(theme.color_fall)
                            .child(format!("{} 跌", item.fall_count)),
                    ),
            )
            .child(div().w_full().h_px().bg(theme.border_primary))
            .child(
                h_flex()
                    .items_center()
                    .text_xs()
                    .gap_2()
                    .child(div().text_color(theme.text_tertiary).child("领涨"))
                    .child(
                        div()
                            .text_color(theme.text_secondary)
                            .child(item.leading_stock.clone()),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .text_color(leading_stock_color)
                            .child(format!("{:+.2}%", item.leading_stock_change_percent)),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.app_state.update(cx, |s, cx| {
                    // s.active_detail = Some(DetailTarget::)
                    s.active_detail = Some(DetailTarget::Board(target_item.clone()));
                    cx.notify();
                })
            }))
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
        v_flex()
            .h_full()
            .child(
                div().pb_2().child(
                    TabBar::new("segmented-tabs")
                        .outline()
                        .selected_index(self.active_index)
                        .on_click(cx.listener(Self::handle_tab_change))
                        .child(
                            Tab::new()
                                .label("行业板块")
                                .prefix(IconName::Building2)
                                .pl_1(),
                        )
                        .child(Tab::new().label("概念板块").prefix(IconName::Bot).pl_1()),
                ),
            )
            .child(
                div()
                    .flex_1()
                    // flex 子项默认 min-height:auto 会被卡片内容顶爆，容器高度等于内容
                    // 高度时 area 视口 == content，滚动永不触发；min_h_0 钳住高度才有视口
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .grid()
                    .grid_cols(4)
                    .gap_3()
                    .p_3()
                    .rounded_md()
                    .bg(theme.bg_secondary)
                    .border_1()
                    .border_color(theme.border_primary)
                    .children(list.into_iter().map(|i| self.render_board_card(i, w, cx))),
            )
    }
}
