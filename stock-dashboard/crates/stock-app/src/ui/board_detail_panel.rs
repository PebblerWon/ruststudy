use std::sync::Arc;

use gpui_kit::assets::IconName as LucideIcon;

use gpui_kit::{
    base::{StyledExt, h_flex, v_flex},
    component::{ActiveTheme, chart::LineChart},
    prelude::FluentBuilder,
    *,
};
use stock_data::{DetailQuote, Kline, PollingHandle, StockBoard};

use crate::utils::format::format_wan_yi;
use crate::utils::local_store::LocalStore;
use crate::{
    bridge::DataBridge,
    ui::{navigation::DetailTarget, polling_util, state::StockAppState, theme::theme_palette},
};

pub struct BoardDetailPanel {
    target: StockBoard,
    app_state: Entity<StockAppState>,
    _bridge: Arc<DataBridge>,
    polling_handle: Vec<PollingHandle>,
    local_store: Arc<LocalStore>,
    klines: Option<Vec<Kline>>,
    detail: Option<DetailQuote>,
}

impl BoardDetailPanel {
    pub fn new(
        bridge: Arc<DataBridge>,
        target: StockBoard,
        local_store: Arc<LocalStore>,
        app_state: Entity<StockAppState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let board_type_code = target.code.clone();
        // let p1 = bridge.get_board_daily_kline(board_type_code);

        let bridge1 = bridge.clone();
        cx.spawn(async move |this, cx| {
            let klines = bridge1.get_board_daily_kline(board_type_code).await;
            // view 已关闭时弱引用升级失败，静默丢弃即可
            let _ = this.update(cx, |s, cx| {
                s.klines = match klines {
                    Ok(list) => Some(list),
                    Err(e) => {
                        tracing::warn!(error = %e, "拉取板块日 K 线失败");
                        None
                    }
                };
                cx.notify();
            });
        })
        .detach();
        Self {
            target,
            app_state: app_state.clone(),
            _bridge: bridge.clone(),
            polling_handle: vec![],
            local_store,
            klines: None,
            detail: None,
        }
    }

    pub fn render_header(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = theme_palette(cx);
        let d = self.detail.as_ref();
        let item = &self.target;
        let text_color = match item.change_percent >= 0.0 {
            true => theme.color_rise,
            false => theme.color_fall,
        };
        h_flex()
            .p_4()
            .bg(theme.bg_secondary)
            .border_1()
            .border_color(theme.border_primary)
            .rounded_lg()
            .items_center()
            .gap_3()
            .child(
                div()
                    .id("board-detail-back")
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .hover(|s| s.cursor_pointer().bg(theme.border_primary))
                    .child(LucideIcon::ArrowLeft)
                    .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
            )
            .child(
                v_flex()
                    .child(div().text_lg().font_bold().child(item.name.clone()))
                    .child(
                        div()
                            .self_start()
                            .text_xs()
                            .bg(theme.bg_tertiary)
                            .text_color(theme.text_tertiary)
                            .px_2()
                            .py_0p5()
                            .child(item.board_type.to_string()),
                    ),
            )
            .child(
                h_flex()
                    .ml_auto()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_2xl()
                            .text_color(text_color)
                            .child(format!("{:+.2}%", item.change_percent)),
                    )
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
                    )
                    .child(
                        v_flex().text_xs().text_center().child("涨/跌").child(
                            h_flex()
                                .gap_1()
                                .text_color(theme.color_rise)
                                .child(format!("{} ", item.rise_count))
                                .child("/")
                                .child(format!("{} ", item.fall_count)),
                        ),
                    ),
            )
    }
    pub fn stop_polling(&self) {
        self.polling_handle.iter().for_each(|i| {
            i.stop();
        });
    }

    pub fn target(&self) -> DetailTarget {
        DetailTarget::Board(self.target.clone())
    }

    pub fn go_back(&self, cx: &mut Context<Self>) {
        self.app_state.update(cx, |s, cx| {
            s.active_detail = None;
            cx.notify();
        })
    }
}
impl Render for BoardDetailPanel {
    fn render(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::prelude::Context<Self>,
    ) -> impl gpui_kit::prelude::IntoElement {
        div()
            .h_full()
            .v_flex()
            .gap_3()
            .p_2()
            .child(self.render_header(cx))
    }
}
