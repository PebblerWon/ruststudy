use gpui_kit::{assets::IconName as LucideIcon, base::v_flex};
use std::sync::Arc;

use gpui_kit::{
    base::{StyledExt, h_flex},
    component::{ActiveTheme, chart::LineChart},
    prelude::FluentBuilder,
    *,
};
use stock_data::{DetailQuote, PollingHandle, TimeLine};

use crate::{
    bridge::DataBridge,
    ui::{
        navigation::DetailTarget,
        polling_util,
        state::StockAppState,
        theme::{AVG_PRICE_COLOR, theme_palette},
    },
};

/// 分时图固定槽位：09:30-11:30 共 121 点 + 13:00-15:00 共 121 点
const TIMELINE_SLOTS: usize = 242;

pub struct DetailPanel {
    target: DetailTarget,
    app_state: Entity<StockAppState>,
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
            |view, data, _cx| {
                // println!("start_polling_quote_detail {:?}", data);

                view.detail = Some(data);
            },
        );

        let p2 = polling_util::spawn_polling_loop(
            bridge.clone(),
            cx,
            move |bridge, tx| bridge.start_polling_quote_timeline(secid2.clone(), tx),
            |view, data, _cx| {
                // println!("start_polling_quote_timeline {:?}", data);
                view.timeline = Some(data)
            },
        );
        Self {
            target,
            app_state: app_state.clone(),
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

    pub fn target(&self) -> DetailTarget {
        self.target.clone()
    }

    pub fn go_back(&self, cx: &mut Context<Self>) {
        self.app_state.update(cx, |s, cx| {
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
                    .child(LucideIcon::ArrowLeft)
                    .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
            )
            .child(
                v_flex()
                    .child(h_flex().gap_3().items_center().children(vec![
                        div().text_lg().font_bold().child(name),
                        div().text_sm().text_color(theme.text_tertiary).child(code),
                    ]))
                    .child(h_flex().items_end().gap_1().children(vec![
                            div()
                                .text_2xl()
                                .text_color(color)
                                .child(d.map_or("--".into(), |x| format!("{:.2}", x.price))),
                            // 大小字号底部对齐：gpui/taffy 的文本叶子不提供真实
                            // 文字基线（leaf 布局 first_baselines 恒 NONE，引擎
                            // 以盒底合成），items_baseline 退化为 items_end；
                            // HighlightStyle 无 font_size，富文本同线混排行不通。
                            // 盒底对齐后两档字号的 descent 差只能手动补偿：
                            // relative+top 下沉小字。3px 为目测初值，换字体/字号
                            // 需微调；若方向反了改负值或挪到大字上。
                            div()
                                .text_sm()
                                .text_color(color)
                                .relative()
                                .top(px(-3.))
                                .child(d.map_or("--".into(), |x| {
                                    format!("{:+.2}   {:+.2}%", x.change, x.change_pct)
                                }))
                        ])),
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
        // 价格线颜色随现价相对昨收（东财惯例）

        let last = t.points.last().map_or(t.pre_close, |p| p.price);
        let price_color = if last >= t.pre_close {
            theme.color_rise
        } else {
            theme.color_fall
        };
        let (lo, hi) = y_domain(t);
        let pc = t.pre_close;
        let (rise, fall) = (theme.color_rise, theme.color_fall);

        let avg = LineChart::new(t.points.iter().cloned())
            .id("tl-avg")
            .x(|p| p.time.clone())
            .y(|p| p.avg_price)
            .point_count(TIMELINE_SLOTS)
            .linear()
            .y_domain(lo, hi)
            .y_axis(true)
            .y_tick_format(|v| format!("{v:.2}"))
            .stroke(AVG_PRICE_COLOR)
            .interactive(false)
            .x_axis(true)
            .x_tick_count(3)
            .grid(false);

        let price = LineChart::new(t.points.iter().cloned())
            .id("tl-price")
            .x(|p| p.time.clone())
            .y(|p| p.price)
            .point_count(TIMELINE_SLOTS)
            .linear()
            .y_domain(lo, hi)
            .y_axis(true)
            .y_tick_format(|v| format!("{v:.2}"))
            .stroke(price_color)
            .reference_line(pc)
            .x_tick_count(3)
            .grid(false)
            .name("价格")
            .tooltip_value(|_, v| format!("{v:.2}").into())
            .tooltip_value_color(move |_, v| if v >= pc { rise } else { fall });
        div()
            .flex_1()
            .min_h(px(320.0))
            .relative()
            .child(div().absolute().inset_0().child(avg))
            .child(div().absolute().inset_0().child(price))
            .into_any_element()
    }
}
/// y 域对称于昨收（东财分时惯例）：上下振幅取两侧较大者，再留 5% 余量。
/// 最小振幅兜底 0.05% 防止横盘日 lo==hi（y_domain 相等时 LineChart 整图不画）
fn y_domain(t: &TimeLine) -> (f64, f64) {
    let pc = t.pre_close;
    let (mut lo, mut hi) = (pc, pc);
    for p in &t.points {
        lo = lo.min(p.price).min(p.avg_price);
        hi = hi.max(p.price).max(p.avg_price);
    }
    let spread = (hi - pc).max(pc - lo).max(pc * 0.0005) * 1.05;
    (pc - spread, pc + spread)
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
            .child(self.render_timeline_chart(cx))
    }
}
