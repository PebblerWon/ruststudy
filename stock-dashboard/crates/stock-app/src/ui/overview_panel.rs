use std::sync::Arc;

use crate::{
    bridge::{self, DataBridge},
    ui::{
        app::{DetailTarget, StockAppState},
        polling_util::spawn_polling_loop,
        theme::{AppThemePalette, theme_palette},
    },
};
use async_channel::Sender;
use gpui_kit::{
    base::{StyledExt, h_flex, v_flex},
    prelude::FluentBuilder,
    *,
};
use stock_data::{IndexQuote, MarketFundFlow, MarketSnapshot, PollingHandle, StockBoard};
use stock_data::{NorthboundSummary, data::normalize::yuan_to_yi};
pub struct IndexSnapshot {
    pub code: String,          // 指数代码 000001.SH
    pub secid: Option<String>, // 新增：完整 secid（"1.000001"）；查表失败为 None
    pub name: String,          // 指数名称：上证指数
    pub last_price: f64,       // 最新点位
    pub change: f64,           // 涨跌额（涨了多少点）
    pub change_pct: f64,       // 涨跌幅（小数，如0.025 = +2.5%）
    pub turnover_amount: f64,  // 成交额
}

/// 北上成交聚合（UI 本地派生状态，非 client 模型）
pub struct NorthDeal {
    pub total_wan: f64,          // 沪+深 deal_amt 之和（万元）
    pub date: chrono::NaiveDate, // 最新行日期（T-1）
}

pub struct OverviewPanel {
    /// 持有 bridge：保住 tokio runtime 生命周期（同 StockApp._bridge）
    _bridge: Arc<DataBridge>,
    snapshots: Vec<IndexSnapshot>,
    polling_handle: Vec<PollingHandle>,
    theme: AppThemePalette,
    app_state: Entity<StockAppState>,
    market_snapshot: Option<MarketSnapshot>,
    market_fund_flow: Option<MarketFundFlow>,
    north_deal: Option<NorthDeal>,
    north_summary: Option<NorthboundSummary>,
    industry_board: Vec<StockBoard>,
    concept_board: Vec<StockBoard>,
}
impl OverviewPanel {
    pub fn new(
        bridge: Arc<DataBridge>,
        cx: &mut Context<Self>,
        app_state: Entity<StockAppState>,
    ) -> Self {
        // let (tx, rx) = async_channel::unbounded::<Vec<IndexQuote>>();
        // let polling_handle1 = bridge.start_polling_index_quotes(tx);
        // cx.spawn(async move |this, cx| {
        //     while let Ok(quotes) = rx.recv().await {
        //         let _ = this.update(cx, |s, cx| {
        //             // s.last_refresh = Some(chrono::Local::now());
        //             s.update_snapshots(quotes);
        //             cx.notify();
        //         });
        //     }
        // })
        // .detach();

        let polling_handle1 = spawn_polling_loop(
            bridge.clone(),
            cx,
            |bridge, tx| bridge.start_polling_index_quotes(tx),
            |s, data| {
                s.update_snapshots(data);
            },
        );

        // let (tx, rx) = async_channel::unbounded::<MarketFundFlow>();
        // let polling_handle2 = bridge.start_polling_market_fund_flow(tx);
        // cx.spawn(async move |this, cx| {
        //     while let Ok(data) = rx.recv().await {
        //         let _ = this.update(cx, |s, cx| {
        //             // s.last_refresh = Some(chrono::Local::now());
        //             s.market_fund_flow = Some(data);
        //             cx.notify();
        //         });
        //     }
        // })
        // .detach();

        let polling_handle2 = spawn_polling_loop(
            bridge.clone(),
            cx,
            |bridge, tx| bridge.start_polling_market_fund_flow(tx),
            |s, data| {
                s.market_fund_flow = Some(data);
            },
        );

        let polling_handle3 = spawn_polling_loop(
            bridge.clone(),
            cx,
            |bridge, tx| bridge.start_polling_northbound_summary(tx),
            |s, data| {
                // s.market_fund_flow = Some(data);
                s.north_summary = data.first().cloned();
            },
        );
        let polling_handle4 = spawn_polling_loop(
            bridge.clone(),
            cx,
            |bridge, tx| bridge.start_polling_industry_board(tx),
            |s, data| {
                // println!("polling_handle4 {:?}", data);
                s.industry_board = data;
            },
        );
        cx.observe(&app_state, Self::handle_app_state_change)
            .detach();

        let north_deal_bridge = bridge.clone();
        cx.spawn(async move |this, cx| {
            let (tx, rx) = async_channel::unbounded::<NorthDeal>();
            let _ = north_deal_bridge.fetch_north_deal(tx);
            while let Ok(data) = rx.recv().await {
                let _ = this.update(cx, |s, cx| {
                    s.north_deal = Some(data);
                });
            }
        })
        .detach();
        let snapshots = Vec::with_capacity(6);
        let theme = theme_palette(cx);
        Self {
            _bridge: bridge,
            snapshots,
            polling_handle: vec![
                polling_handle1,
                polling_handle2,
                polling_handle3,
                polling_handle4,
            ],
            theme,
            app_state,
            market_snapshot: None,
            market_fund_flow: None,
            north_deal: None,
            north_summary: None,
            industry_board: vec![],
            concept_board: vec![],
        }
    }

    fn handle_app_state_change(&mut self, _state: Entity<StockAppState>, cx: &mut Context<Self>) {
        let all_a_codes = &_state.read(cx).all_a_codes;
        let bridge = self._bridge.clone();
        if let Some(codes) = all_a_codes {
            if codes.len() > 0 {
                let (tx, rx) = async_channel::unbounded::<stock_data::MarketSnapshot>();
                let _ = bridge.start_polling_market_snapshot(tx);
                cx.spawn(async move |this, cx| {
                    while let Ok(market_snapshot) = rx.recv().await {
                        let _ = this.update(cx, |s, cx| {
                            // s.last_refresh = Some(chrono::Local::now());
                            s.market_snapshot = Some(market_snapshot);
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
        }
    }
    fn update_snapshots(&mut self, new_snapshots: Vec<IndexQuote>) {
        println!("receive index_quotes: {:?}", new_snapshots);
        let new_snapshots: Vec<IndexSnapshot> = new_snapshots
            .into_iter()
            .map(|quote| IndexSnapshot {
                code: quote.code.clone(),
                secid: Some(format!("{}.{}", quote.market, quote.code.clone())),
                name: quote.name,
                last_price: quote.price,
                change: quote.change,
                change_pct: quote.change_pct,
                turnover_amount: quote.amount,
            })
            .collect();
        self.snapshots = new_snapshots;
    }
    fn render_indicator_cards(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = theme_palette(cx);
        h_flex().gap_3().w_full().justify_between().children(
            self.snapshots
                .iter()
                .enumerate()
                .map(|(ix, snap)| self.render_snapshot_card(ix, snap, cx)),
        )
    }

    fn card(&self, id: impl Into<ElementId>) -> Stateful<Div> {
        let theme = self.theme;
        // 卡片自身高亮用 .hover() 且必须带唯一 .id()：

        // 2) 无 .id() 的 .hover() 样式判定虽在 paint 期实时读 hit-test，但 hover
        //    进入/离开不会触发重绘（listener 依赖 element_state 才会 notify），
        //    高亮显隐只能等轮询等外力重绘，表现为明显卡顿/残留
        // 加 .id() 后 hover 状态变化瞬间 notify 当前视图，事件驱动即时刷新
        // （均已用 gpui test-support 对照实验验证，见 scratch/group_hover_probe）
        v_flex()
            .id(id)
            .w_full()
            .p_3()
            .border(px(1.))
            .border_color(theme.border_primary)
            .rounded_xl()
            .hover(|style| style.shadow_md())
    }
    fn render_snapshot_card(
        &self,
        ix: usize,
        snap: &IndexSnapshot,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let color = match snap.change_pct >= 0.0 {
            true => self.theme.color_rise,
            false => self.theme.color_fall,
        };
        let theme = self.theme;
        let secid = snap.secid.clone();
        let code = snap.code.clone();
        let name = snap.name.clone();
        self.card(("index-card", ix))
            .when_some(secid.clone(), |el, secid| {
                el.on_click(cx.listener(move |this, _, _, cx| {
                    this.app_state.update(cx, |s, cx| {
                        s.active_detail = Some(DetailTarget::Index {
                            secid: secid.clone(),
                            code: code.clone(),
                            name: name.clone(),
                        });
                        cx.notify();
                    })
                }))
            })
            .child(
                div()
                    .text_sm()
                    .text_color(theme.text_secondary)
                    .child(snap.name.clone()),
            )
            .child(
                div()
                    .text_xl()
                    .text_color(color)
                    .child(snap.last_price.clone().to_string()),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(color)
                    .child(format!("{:+.2}%   {}", snap.change_pct, snap.change)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_tertiary)
                    .child(format!("成交 {:.2}亿", snap.turnover_amount)),
            )
    }

    fn pct(a: f64, b: f64) -> String {
        if b == 0.0 {
            return "--".to_string();
        }
        format!("{:.2}", a / b)
    }
    fn render_market_content(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let color = theme.color_rise;
        let market_snapshot = &self.market_snapshot;
        let strongest_board = self.industry_board.first();
        div()
            .grid()
            .grid_cols(3)
            .grid_rows(2)
            .gap_3()
            .w_full()
            .justify_between()
            .children(vec![
                self.card(("market-card", 0usize))
                    .h_32()
                    .child(
                        div()
                            .mb_2()
                            .text_sm()
                            .text_color(theme.text_secondary)
                            .font_bold()
                            .child(format!("市场涨跌")),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .text_2xl()
                            .text_color(theme.color_rise)
                            .children(vec![
                                div().text_color(theme.color_rise).child(
                                    market_snapshot
                                        .as_ref()
                                        .map_or("--".to_string(), |s| s.up_count.to_string()),
                                ),
                                div().text_color(theme.text_tertiary).child(" / "),
                                div().text_color(theme.color_fall).child(
                                    market_snapshot
                                        .as_ref()
                                        .map_or("--".to_string(), |s| s.down_count.to_string()),
                                ),
                            ]),
                    )
                    .child(
                        h_flex()
                            .mt_auto()
                            .justify_between()
                            .text_xs()
                            .text_color(theme.text_tertiary)
                            .children(vec![
                                div().child("上涨 / 下跌"),
                                div().child(format!(
                                    "{}平",
                                    market_snapshot
                                        .as_ref()
                                        .map_or("--".to_string(), |s| s.flat_count.to_string())
                                )),
                            ]),
                    ),
                self.card(("market-card", 1usize))
                    .h_32()
                    .child(
                        div()
                            .mb_2()
                            .text_sm()
                            .text_color(theme.text_secondary)
                            .font_bold()
                            .child(format!("涨跌停")),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .text_2xl()
                            .text_color(theme.color_rise)
                            .children(vec![
                                div().text_color(theme.color_rise).child(
                                    market_snapshot
                                        .as_ref()
                                        .map_or("--".to_string(), |s| s.limit_up.to_string()),
                                ),
                                div().text_color(theme.text_tertiary).child("/"),
                                div().text_color(theme.color_fall).child(
                                    market_snapshot
                                        .as_ref()
                                        .map_or("--".to_string(), |s| s.limit_down.to_string()),
                                ),
                            ]),
                    )
                    .child(
                        h_flex()
                            .mt_auto()
                            .justify_between()
                            .text_xs()
                            .text_color(theme.text_tertiary)
                            .children(vec![div().child("涨停 / 跌停")]),
                    ),
                self.card(("market-card", 2usize))
                    .h_32()
                    .child(
                        div()
                            .mb_2()
                            .text_sm()
                            .text_color(theme.text_secondary)
                            .font_bold()
                            .child(format!("全市场成交额")),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .text_2xl()
                            .text_color(theme.text_secondary)
                            .child(market_snapshot.as_ref().map_or("--".to_string(), |s| {
                                // 注意：不能写成 format!("{:.2}亿", s.total_amount.to_string())，
                                // {:.2} 对字符串是截取前 2 字符，会把 10456.78 显示成 "10亿"
                                format!("{:.2}亿", s.total_amount)
                            })),
                    )
                    .child(
                        h_flex()
                            .mt_auto()
                            .justify_between()
                            .text_xs()
                            .text_color(theme.text_tertiary)
                            .child(format!("A 股实时成交额快照")),
                    ),
                self.card(("market-card", 3usize))
                    .h_32()
                    .child(
                        div()
                            .mb_2()
                            .text_sm()
                            .text_color(theme.text_secondary)
                            .font_bold()
                            .child(format!("北向成交占比%")),
                    )
                    .child(
                        h_flex()
                            .items_end()
                            .gap_2()
                            .text_2xl()
                            .text_color(theme.text_secondary)
                            .children(vec![
                                div().child(format!(
                                    "{}%",
                                    Self::pct(
                                        self.north_deal.as_ref().map_or(0.0, |d| d.total_wan),
                                        self.market_snapshot
                                            .as_ref()
                                            .map_or(0.0, |s| s.total_amount),
                                    )
                                )),
                                div()
                                    .text_xs()
                                    .text_color(theme.text_tertiary)
                                    .child(format!(
                                        "{}",
                                        self.north_deal.as_ref().map_or("--".to_string(), |s| s
                                            .date
                                            .format("%Y-%m-%d")
                                            .to_string()),
                                    )),
                            ]),
                    )
                    .child(
                        h_flex()
                            .mt_auto()
                            .justify_between()
                            .text_xs()
                            .text_color(theme.text_tertiary)
                            .children(vec![
                                div().child(format!(
                                    "上涨 {} / 下跌 {}",
                                    self.north_summary
                                        .as_ref()
                                        .map_or("--".to_string(), |d| d.up_count.to_string()),
                                    self.north_summary
                                        .as_ref()
                                        .map_or("--".to_string(), |d| d.down_count.to_string())
                                )),
                                div().child(format!("沪股通")),
                            ]),
                    ),
                self.card(("market-card", 4usize))
                    .h_32()
                    .child(
                        div()
                            .mb_2()
                            .text_sm()
                            .text_color(theme.text_secondary)
                            .font_bold()
                            .child(format!("大盘主力")),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .text_2xl()
                            .text_color(theme.text_secondary)
                            .child(
                                self.market_fund_flow
                                    .as_ref()
                                    .map_or("--".to_string(), |s| {
                                        format!("{:.2}亿", yuan_to_yi(s.main_net_inflow))
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .mt_auto()
                            .justify_between()
                            .text_xs()
                            .text_color(theme.text_tertiary)
                            .children(vec![
                                div().child(
                                    self.market_fund_flow
                                        .as_ref()
                                        .map_or("--".to_string(), |s| {
                                            format!("占比 {:.2}%", s.main_net_inflow_percent)
                                        }),
                                ),
                                div().child(
                                    self.market_fund_flow
                                        .as_ref()
                                        .map_or("--".to_string(), |s| format!("{}", s.date)),
                                ),
                            ]),
                    ),
                self.card(("market-card", 5usize))
                    .h_32()
                    .child(
                        div()
                            .mb_2()
                            .text_sm()
                            .text_color(theme.text_secondary)
                            .font_bold()
                            .child(format!("最强板块")),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .text_2xl()
                            .text_color(theme.text_secondary)
                            .child(
                                strongest_board.map_or("--".to_string(), |s| s.name.to_string()),
                            ),
                    )
                    .child(
                        h_flex()
                            .mt_auto()
                            .justify_between()
                            .text_xs()
                            .text_color(theme.text_tertiary)
                            .children(vec![
                                div()
                                    .text_color(strongest_board.map_or(theme.text_tertiary, |s| {
                                        match s.change_percent > 0.0 {
                                            true => theme.color_rise,
                                            false => theme.color_fall,
                                        }
                                    }))
                                    .child(strongest_board.map_or("--".to_string(), |s| {
                                        format!("{:+.2}%", s.change_percent)
                                    })),
                                div().child(format!("行业强度")),
                            ]),
                    ),
            ])
    }
}
impl Render for OverviewPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .h_full()
            .v_flex()
            .gap_3()
            .child(self.render_indicator_cards(window, cx))
            .child(self.render_market_content(cx))
    }
}
