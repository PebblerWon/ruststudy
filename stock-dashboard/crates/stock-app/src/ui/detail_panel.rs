use std::sync::Arc;

use gpui_kit::{
    base::{StyledExt, h_flex},
    component::ActiveTheme,
    prelude::FluentBuilder,
    *,
};
use stock_data::{DetailQuote, PollingHandle, TimeLine};

use crate::{
    bridge::DataBridge,
    ui::{
        app::{DetailTarget, StockAppState},
        polling_util,
        theme::theme_palette,
    },
};

/// 分时图固定槽位：09:30-11:30 共 121 点 + 13:00-15:00 共 121 点
const TIMELINE_SLOTS: usize = 242;

pub struct DetailPanel {
    target: DetailTarget,
    app_stae: Entity<StockAppState>,
    _bridge: Arc<DataBridge>,
    polling_handle: Vec<PollingHandle>,
    detail: Option<DetailQuote>,
    timeline: Option<TimeLine>,
}

impl DetailPanel {
    pub fn new(
        bridge: Arc<DataBridge>,
        target: DetailTarget,
        app_state: Entity<StockAppState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let secid1 = target.secid().to_string();
        let secid2 = target.secid().to_string();
        let p1 = polling_util::spawn_polling_loop(
            bridge.clone(),
            cx,
            move |bridge, tx| bridge.start_polling_quote_detail(secid1.clone(), tx),
            |view, data| {
                // println!("start_polling_quote_detail {:?}", data);

                view.detail = Some(data);
            },
        );

        let p2 = polling_util::spawn_polling_loop(
            bridge.clone(),
            cx,
            move |bridge, tx| bridge.start_polling_quote_timeline(secid2.clone(), tx),
            |view, data| {
                // println!("start_polling_quote_timeline {:?}", data);
                view.timeline = Some(data)
            },
        );
        Self {
            target,
            app_stae: app_state.clone(),
            _bridge: bridge,
            polling_handle: vec![p1, p2],
            detail: None,
            timeline: None,
        }
    }
    pub fn stop_polling(&self) {
        for h in &self.polling_handle {
            h.stop();
        }
    }

    pub fn target(&self) -> &DetailTarget {
        &self.target
    }

    pub fn go_back(&self, cx: &mut Context<Self>) {
        self.app_stae.update(cx, |s, cx| {
            s.active_detail = None;
            cx.notify();
        })
    }

    fn render_header(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = theme_palette(cx);
        let d = self.detail.as_ref();
        let name = self.target.name().to_string();
        let code = self.target.code().to_string();
        let color = d.map_or(theme.text_secondary, |x| {
            if x.price >= x.pre_close {
                theme.color_rise
            } else {
                theme.color_fall
            }
        });
        h_flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .id("detail-back")
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .hover(|s| s.cursor_pointer().bg(theme.border_primary))
                    .child("← 返回")
                    .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
            )
            .child(div().text_lg().font_bold().child(name))
            .child(div().text_sm().text_color(theme.text_tertiary).child(code))
            .child(
                div()
                    .text_2xl()
                    .text_color(color)
                    .child(d.map_or("--".into(), |x| format!("{:.2}", x.price))),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(color)
                    .child(d.map_or("--".into(), |x| {
                        format!("{:+.2}   {:+.2}%", x.change, x.change_pct)
                    })),
            )
    }

    fn render_quote_grid(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = theme_palette(cx);
        let detail = self.detail.as_ref();
        if let Some(d) = detail {
            let color = match d.price >= d.pre_close {
                true => theme.color_rise,
                false => theme.color_fall,
            };
            div()
                .rounded_xl()
                .border_1()
                .p_2()
                .border_color(theme.border_primary)
                .grid()
                .grid_cols(6)
                .gap_y_2()
                .text_xs()
                .items_center()
                .children(vec![
                    div()
                        .child(div().text_color(theme.text_secondary).child("今开"))
                        .child(div().text_color(color).child(d.open.to_string())),
                    div()
                        .child(div().text_color(theme.text_secondary).child("昨收"))
                        .child(div().text_color(color).child(d.pre_close.to_string())),
                    div()
                        .child(div().text_color(theme.text_secondary).child("最高"))
                        .child(div().text_color(color).child(d.high.to_string())),
                    div()
                        .child(div().text_color(theme.text_secondary).child("最低"))
                        .child(div().text_color(color).child(d.low.to_string())),
                    div()
                        .child(div().text_color(theme.text_secondary).child("成交量"))
                        .child(div().text_color(color).child(format!("{:.2}亿", d.volume))),
                    div()
                        .child(div().text_color(theme.text_secondary).child("成交额"))
                        .child(div().text_color(color).child(format!("{:.2}亿", d.amount))),
                ])
                .when_some(d.turnover_rate, |v, a| {
                    v.child(
                        div()
                            .child(div().text_color(theme.text_secondary).child("换手率"))
                            .child(div().child(format!("{:.2}%", a))),
                    )
                })
                .when_some(d.pe, |v, a| {
                    v.child(
                        div()
                            .child(div().text_color(theme.text_secondary).child("市盈率"))
                            .child(div().child(format!("{:.2}", a))),
                    )
                })
                .when_some(d.pb, |v, a| {
                    v.child(
                        div()
                            .child(div().text_color(theme.text_secondary).child("市净率"))
                            .child(div().child(format!("{:.2}", a))),
                    )
                })
                .when_some(d.total_mv, |v, a| {
                    v.child(
                        div()
                            .child(div().text_color(theme.text_secondary).child("总市值"))
                            .child(div().child(format!("{:.2}亿元", a))),
                    )
                })
                .when_some(d.circ_mv, |v, a| {
                    v.child(
                        div()
                            .child(div().text_color(theme.text_secondary).child("流通市值"))
                            .child(div().child(format!("{:.2}亿元", a))),
                    )
                })
        } else {
            div()
        }
    }

    fn render_timeline_chart(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = theme_palette(cx);
        let Some(t) = self
            .timeline
            .as_ref()
            .filter(|t| !t.points.is_empty() && t.pre_close > 0.0)
        else {
            return div()
                .flex_1()
                .min_h(px(320.))
                .items_center()
                .justify_center()
                .text_color(theme.text_tertiary)
                .child("暂无分时数据")
                .into_any_element();
        };
        div().into_any_element()
    }
}

impl Render for DetailPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .h_full()
            .v_flex()
            .gap_3()
            .p_2()
            .child(self.render_header(cx))
            .child(self.render_quote_grid(cx))
    }
}
