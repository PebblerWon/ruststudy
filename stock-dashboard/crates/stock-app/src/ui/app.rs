use std::sync::Arc;

use gpui_kit::ParentElement as _;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::{Button, h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::sidebar::{
    Sidebar, SidebarFooter, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem,
};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;

use crate::bridge::DataBridge;
use crate::ui::board_detail_panel::BoardDetailPanel;
use crate::ui::boards_panel::BoardsPanel;
use crate::ui::detail_panel::DetailPanel;
use crate::ui::navigation::DetailTarget;
use crate::ui::overview_panel::OverviewPanel;
use crate::ui::ranklist_panel::RanklistPanel;
use crate::ui::search_list::SearchList;
use crate::ui::state::StockAppState;
use crate::utils::local_store::LocalStore;
use gpui_kit::*;

#[derive(Clone)]
pub enum AppPanel {
    Overview(Entity<OverviewPanel>),
    Ranklist(Entity<RanklistPanel>),
    Boards(Entity<BoardsPanel>),
}

pub struct StockAppMenuItem {
    label: String,
    key: String,
    /// 关联的面板，任意实现 Render 的 View Entity
    panel: AppPanel,
    /// 菜单图标用完整 Lucide 目录（gpui_kit::assets::IconName）——
    /// component::IconName 只是保留子集，无榜单语义图标
    icon: LucideIcon,
}

pub enum DetailView {
    Security(Entity<DetailPanel>),
    Board(Entity<BoardDetailPanel>),
}
impl DetailView {
    pub fn stop_polling(&self, cx: &App) {
        match self {
            DetailView::Board(e) => e.read(cx).stop_polling(),
            DetailView::Security(e) => e.read(cx).stop_polling(),
        }
    }
    pub fn target<'a>(&self, cx: &'a App) -> DetailTarget {
        match self {
            DetailView::Board(e) => e.read(cx).target(),
            DetailView::Security(e) => e.read(cx).target(),
        }
    }
}
pub struct StockApp {
    collapsed: bool,
    active_key: String,

    menus: Vec<StockAppMenuItem>,
    /// 持有 bridge：保住 tokio runtime 生命周期，
    /// 否则 gpui 丢弃启动闭包后 Arc 归零，runtime 被提前 drop
    _bridge: Arc<DataBridge>,
    app_state: Entity<StockAppState>,
    detail: Option<DetailView>,
    search_list: Entity<SearchList>,
    local_store: Arc<LocalStore>,
    // boards: Entity<BoardsPanel>,
}

impl StockApp {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        bridge: Arc<DataBridge>,
        local_store: Arc<LocalStore>,
    ) -> Self {
        let app_state = cx.new(|cx| StockAppState::new());
        let overview_panel =
            cx.new(|cx| OverviewPanel::new(bridge.clone(), app_state.clone(), window, cx));
        let ranklist_panel = cx.new(|cx| RanklistPanel::new(bridge.clone(), window, cx));
        let boards_panel =
            cx.new(|cx| BoardsPanel::new(bridge.clone(), app_state.clone(), window, cx));
        let menus = vec![
            StockAppMenuItem {
                label: "总览".into(),
                key: "overview".into(),
                panel: AppPanel::Overview(overview_panel),
                icon: LucideIcon::LayoutDashboard,
            },
            StockAppMenuItem {
                label: "榜单".into(),
                key: "ranklist".into(),
                panel: AppPanel::Ranklist(ranklist_panel),
                icon: LucideIcon::TrendingUp,
            },
            StockAppMenuItem {
                label: "板块".into(),
                key: "boards".into(),
                panel: AppPanel::Boards(boards_panel),
                icon: LucideIcon::Layers,
            },
        ];

        cx.observe(&app_state, Self::handle_detail_change).detach();

        let search_list = cx.new(|cx| {
            SearchList::new(
                bridge.clone(),
                {
                    let app = app_state.clone();
                    move |result, _, cx| {
                        if let Some(t) = DetailTarget::from_search(result) {
                            app.update(cx, |s, cx| {
                                s.active_detail = Some(t);
                                cx.notify();
                            });
                        }
                    }
                },
                local_store.clone(),
                window,
                cx,
            )
        });

        let mock_board_detail_target = stock_data::StockBoard {
            rank: 1,
            name: "横向通用软件".to_string(),
            code: "BK1448".to_string(),
            price: 123456.789,
            change: 12.34,
            change_percent: 1.23,
            total_market_cap: 12345678.9,
            turnover_rate: 1.23,
            rise_count: 12,
            fall_count: 34,
            leading_stock: "测试123".to_string(),
            leading_stock_change_percent: 12.34,
            board_type: "行业板块".to_string(),
        };
        let mock_board_detail = cx.new(|cx| {
            BoardDetailPanel::new(
                bridge.clone(),
                mock_board_detail_target,
                local_store.clone(),
                app_state.clone(),
                cx,
            )
        });
        Self {
            collapsed: false,
            active_key: menus[2].key.clone(),
            menus,
            _bridge: bridge.clone(),
            app_state,
            // detail: None,
            detail: Some(DetailView::Board(mock_board_detail)),
            search_list,
            local_store: local_store.clone(),
        }
    }

    fn handle_detail_change(&mut self, _e: Entity<StockAppState>, cx: &mut Context<Self>) {
        let target = self.app_state.read(cx).active_detail.clone();
        match target {
            None => {
                self.close_detail(cx);
            }
            Some(t) => {
                let stale = self.detail.as_ref().map_or(true, |p| p.target(cx) != t);

                if stale {
                    self.close_detail(cx);
                    let bridge = self._bridge.clone();
                    let app_state = self.app_state.clone();
                    match t {
                        DetailTarget::Board(p) => {
                            self.detail = Some(DetailView::Board(cx.new(|cx| {
                                BoardDetailPanel::new(
                                    bridge,
                                    p,
                                    self.local_store.clone(),
                                    app_state,
                                    cx,
                                )
                            })))
                        }
                        _ => {
                            self.detail = Some(DetailView::Security(
                                cx.new(|cx| DetailPanel::new(bridge, t, app_state, cx)),
                            ))
                        }
                    }
                }
            }
        }
        cx.notify();
    }
    fn close_detail(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.detail.take() {
            p.stop_polling(cx);
        }
    }

    fn render_main_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let content_panel = self
            .menus
            .iter()
            .find(|item| item.key == self.active_key)
            .map(|i| i.panel.clone());

        let content_elm = if let Some(detail) = &self.detail {
            match detail {
                DetailView::Board(v) => v.clone().into_any_element(),
                DetailView::Security(v) => v.clone().into_any_element(),
            }
        } else if let Some(panel) = content_panel {
            match panel {
                AppPanel::Overview(v) => v.clone().into_any_element(),
                AppPanel::Ranklist(v) => v.clone().into_any_element(),
                AppPanel::Boards(v) => v.clone().into_any_element(),
            }
        } else {
            div().child("开发中...").into_any_element()
        };

        v_flex()
            .h_full()
            .flex_1()
            .min_w_0()
            .gap_4()
            .p_4()
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(self.search_list.clone()),
            )
            .child(
                div()
                    // .overflow_y_scrollbar()
                    .flex_1()
                    // 面板根用 h_full 撑满，此层必须钳住高度（min_h_0），否则被子
                    // 内容撑开后 100% 解析到的是被撑大的高度，面板内部滚动全失效
                    .min_h_0()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().border)
                    .p_2()
                    .child(content_elm),
            )
    }

    fn render_sidebar(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SidebarGroup<SidebarMenu> {
        SidebarGroup::new("A股看板").child(SidebarMenu::new().children(self.menus.iter().map(
            |menu_item| {
                let key = menu_item.key.clone();
                SidebarMenuItem::new(&menu_item.label)
                    .icon(menu_item.icon.clone())
                    .active(self.active_key == key)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.active_key = key.clone();
                        cx.notify();
                    }))
            },
        )))
    }

    fn handle_toggle_collapsed(
        &mut self,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.collapsed = !self.collapsed;
        cx.notify();
    }

    // fn handle_search_
}
impl Render for StockApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let icon_collapsed = self.collapsed;
        h_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(
                Sidebar::new("sidebar")
                    .collapsible(true)
                    .collapsed(icon_collapsed)
                    .w(px(240.))
                    .header(
                        // 折叠态真实宽度算式（sidebar/mod.rs:433-444）：侧栏 48px
                        // - 外层包装 px_2*2(16px) - SidebarHeader 默认 p_2*2(16px) = 16px，
                        // size_8 溢出被 Sidebar overflow_hidden 裁碎——原先“点 icon 周围
                        // 不响应”的根源。折叠态 p_0 去掉内层 padding，32px 让给按钮占满
                        SidebarHeader::new()
                            .when(icon_collapsed, |this| this.p_0())
                            .child(
                                // base::Button 是无样式原语，视觉与点击热区统一收进 Button。
                                // hover 互斥双分支：div.rs 的 hover() 带
                                // debug_assert(hover_style 只许 set 一次)，链两次会 panic
                                Button::new("collapse")
                                    .flex_shrink_0()
                                    .size_8()
                                    .rounded(cx.theme().radius)
                                    .child(Icon::new(IconName::GalleryVerticalEnd))
                                    .on_click(cx.listener(Self::handle_toggle_collapsed))
                                    .when(icon_collapsed, |this| {
                                        this.text_color(cx.theme().foreground)
                                            .hover(|s| s.bg(cx.theme().tokens.sidebar_accent))
                                    })
                                    .when(!icon_collapsed, |this| {
                                        this.bg(cx.theme().sidebar_primary)
                                            .text_color(cx.theme().sidebar_primary_foreground)
                                            .hover(|s| {
                                                s.bg(cx.theme().sidebar_primary.opacity(0.85))
                                            })
                                    }),
                            )
                            .when(!icon_collapsed, |this| {
                                this.child(
                                    h_flex()
                                        .flex_1()
                                        .justify_between()
                                        .overflow_hidden()
                                        .child("Rust Stock")
                                        .child(
                                            // SidebarToggleButton 去不掉默认 hover：它没实现 Styled，
                                            // 且内部 .hover() 注册在用户样式 refine 之后，静态样式永远盖不过。
                                            // header 本身已有整块 hover 高亮，换成无样式的 base::Button
                                            // 消除双层变色；不加 .hover() 即无 hover 效果
                                            Button::new("collapse-toggle")
                                                .size_6()
                                                .rounded_sm()
                                                .child(Icon::new(IconName::PanelLeftClose))
                                                .on_click(
                                                    cx.listener(Self::handle_toggle_collapsed),
                                                ),
                                        ),
                                )
                            }),
                    )
                    .child(self.render_sidebar(window, cx))
                    .footer(
                        SidebarFooter::new().child(
                            div()
                                .flex()
                                .items_center()
                                .gap_x_2()
                                .rounded(cx.theme().radius)
                                .text_sm()
                                .child(Icon::new(IconName::Settings))
                                .when(!icon_collapsed, |this| this.child("设置")),
                        ),
                    ),
            )
            .child(self.render_main_content(window, cx))
    }
}
