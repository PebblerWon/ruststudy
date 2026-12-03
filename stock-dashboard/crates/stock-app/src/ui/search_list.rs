use std::sync::Arc;
use std::time::Duration;

use gpui_kit::ParentElement as _;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::input::{InputBaseState, InputEvent, InputMode};
use gpui_kit::base::{Button, h_flex};
use gpui_kit::component::Icon;
use gpui_kit::component::label::Label;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::popover::Popover;

use gpui_kit::*;
use stock_data::common::types::{SearchResult, SearchResultType};

use crate::bridge::DataBridge;
use crate::utils::local_store::LocalStore;
use gpui_kit::component::list::{List, ListDelegate, ListEvent, ListItem, ListState};
use gpui_kit::component::{ActiveTheme, IndexPath};

/// 双 section 列表:section 0 = 搜索历史,section 1 = 搜索结果。
/// items_count 为 0 的 section 连同 header 一起被库跳过(list/delegate.rs NOTE),
/// 两侧互不干扰,不会渲染出孤儿标题。
pub struct SearchListDelegate {
    items: Vec<SearchResult>,
    selected_index: Option<IndexPath>,
    history_items: Vec<SearchResult>,
    /// 清除按钮在 delegate 内直接清盘:on_click 的 listener 上下文是
    /// ListState,摸不到外层 SearchList 的 local_store,只能自带一份 Arc
    local_store: Arc<LocalStore>,
}

impl SearchListDelegate {
    /// Confirm 分流与 render_item 共用的取数入口,避免两处索引逻辑各自漂移
    fn section_items(&self, section: usize) -> &[SearchResult] {
        if section == 0 {
            &self.history_items
        } else {
            &self.items
        }
    }
}

impl ListDelegate for SearchListDelegate {
    type Item = ListItem;

    fn sections_count(&self, _cx: &App) -> usize {
        2
    }

    fn items_count(&self, section: usize, _cx: &App) -> usize {
        self.section_items(section).len()
    }

    fn render_section_header(
        &mut self,
        section: usize,
        _window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<impl IntoElement> {
        if section != 0 || self.history_items.is_empty() {
            return None;
        }
        Some(
            h_flex()
                .justify_between()
                .px_3()
                .pt_2()
                .pb_1()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(Label::new("最近搜索"))
                .child(
                    Button::new("clear")
                        .cursor_pointer()
                        .child("清除")
                        .on_click(cx.listener(|this, b, c, cx| {
                            let d = this.delegate_mut();
                            // 内存 + 磁盘双清;写盘失败仅记日志,UI 照常清空
                            let _ = d
                                .local_store
                                .clear_search_history()
                                .map_err(|e| println!("清空搜索历史失败: {:?}", e));
                            d.history_items.clear();
                            cx.notify();
                        })),
                ),
        )
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let is_history = ix.section == 0;
        let item = self.section_items(ix.section).get(ix.row)?;
        // 历史 = 时钟,结果 = 放大镜;两列都带图标,保证左缘对齐
        let icon = if is_history {
            LucideIcon::Clock
        } else {
            LucideIcon::Search
        };
        Some(
            ListItem::new(ix)
                .selected(Some(ix) == self.selected_index)
                .text_xs()
                .child(
                    h_flex()
                        .justify_between()
                        .gap_2()
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Icon::new(icon)
                                        .w_3()
                                        .h_3()
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .child(Label::new(item.name.clone())),
                        )
                        .child(
                            Label::new(item.code.clone()).text_color(cx.theme().muted_foreground),
                        ),
                ),
        )
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) {
        self.selected_index = ix;
        cx.notify();
    }
}

pub struct SearchList {
    search_state: Entity<InputState>,
    list: Entity<ListState<SearchListDelegate>>,
    popover_open: bool,
    /// true = 处于"历史/回填态"。Confirm 回填的 "name (code)" 是显示文本
    /// 而非查询词,回填后打开浮层应展示历史;用户真正编辑文本时退出。
    showing_history: bool,
    /// 必须持有：Subscription 被 drop 即退订，Confirm 事件就再也收不到了
    _subscriptions: Vec<Subscription>,
    seq: u64,
    bridge: Arc<DataBridge>,
    on_navigate: Box<dyn Fn(&SearchResult, &mut Window, &mut App)>,
    local_store: Arc<LocalStore>,
}

impl SearchList {
    pub fn new<F>(
        bridge: Arc<DataBridge>,
        on_navigate: F,
        local_store: Arc<LocalStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self
    where
        F: Fn(&SearchResult, &mut Window, &mut App) + 'static,
    {
        let search_state =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索股票、板块..."));
        let history_items = local_store.load_search_history().unwrap_or_default();
        let list = cx.new(|cx| {
            ListState::new(
                SearchListDelegate {
                    items: vec![],
                    selected_index: None,
                    history_items,
                    local_store: local_store.clone(),
                },
                window,
                cx,
            )
            .searchable(false)
        });
        let subscription = cx.subscribe_in(&list, window, Self::handle_list_event);
        let input_subscription = cx.subscribe_in(&search_state, window, Self::handle_input_event);
        Self {
            search_state: search_state,
            list,
            popover_open: false,
            showing_history: true,
            _subscriptions: vec![subscription, input_subscription],
            seq: 0,
            bridge: bridge.clone(),
            on_navigate: Box::new(on_navigate),
            local_store,
        }
    }

    fn handle_list_event(
        &mut self,
        _list: &Entity<ListState<SearchListDelegate>>,
        event: &ListEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ListEvent::Confirm(ix) => {
                // 按 section 分流取数:section 0 历史、section 1 结果
                let picked = self
                    .list
                    .read(cx)
                    .delegate()
                    .section_items(ix.section)
                    .get(ix.row)
                    .cloned();
                if let Some(r) = picked {
                    let _ = self
                        .local_store
                        .append_search_history(r.clone())
                        .map_err(|e| println!("{:?}", e));
                    (self.on_navigate)(&r, window, cx);
                    // 回填选中项。set_value 是程序化写入：库契约保证写入期间
                    // emit_events=false，不 emit InputEvent::Change，所以
                    // handle_input_event 收不到事件、不会触发 perform_search，
                    // 不需要任何防循环标志（gpui-base input/base/state.rs L1093）
                    self.search_state.update(cx, |state, cx| {
                        state.set_value(format!("{} ({})", r.name, r.code), window, cx);
                    });
                    // 回填文本不是查询词,进入回填态:下次打开浮层展示历史
                    self.showing_history = true;
                }
                self.popover_open = false;
                cx.notify();
            }
            _ => (),
        }
    }

    fn handle_input_event(
        &mut self,
        state: &Entity<InputBaseState<InputMode>>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                let text = state.read(cx).value();
                // 用户真正编辑文本:空 = 历史模式,非空 = 搜索模式。
                // set_value 回填不发 Change(库契约),不会误清回填态
                self.showing_history = text.is_empty();
                self.perform_search(&text, window, cx).detach();
            }
            _ => (),
        }
    }

    /// 进入历史模式:读盘刷新历史 + 清空搜索结果。
    /// 触发点:输入被清空(Change 空文本)、浮层打开且输入为空或处于回填态。
    fn show_history(&mut self, cx: &mut Context<Self>) {
        let history = self.local_store.load_search_history().unwrap_or_default();
        self.list.update(cx, |list, cx| {
            let d = list.delegate_mut();
            d.items.clear();
            d.history_items = history;
            cx.notify();
        });
    }

    fn perform_search(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        self.seq += 1;
        let my_seq = self.seq;

        if query.is_empty() {
            self.show_history(cx);
            return Task::ready(());
        }
        let bridge = self.bridge.clone();
        let query = query.to_string();
        cx.spawn_in(window, async move |this, cx| {
            // 防抖 250ms：IME 组合期每个预编辑变化都触发一次 Change。
            // 用库同款 timer API（list.rs L314），不要引入 tokio 的 sleep——
            // 这个 task 跑在 gpui executor 上，不是 tokio runtime！
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let stale = this.update(cx, |search_list, _| search_list.seq != my_seq);
            if stale.unwrap_or(true) {
                return;
            }

            let result = cx
                .background_spawn(async move { bridge.search_stocks(&query) })
                .await;
            // 写回。请求飞行期间又输入了？seq 不匹配，旧结果绝不覆盖新输入
            let _ = this.update_in(cx, |search_list, _, cx| {
                let seq = search_list.seq;
                if seq != my_seq {
                    return;
                }
                search_list.list.update(cx, |a, cx| {
                    let d = a.delegate_mut();
                    d.items = result
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|s| {
                            s.category.as_ref().is_some_and(|c| {
                                *c == SearchResultType::Stock || *c == SearchResultType::Index
                            })
                        })
                        .collect();
                    // 搜索模式下隐藏历史 section:历史对当前查询是噪音,
                    // items_count 归零后库自动跳过整个 section 连同 header
                    d.history_items.clear();
                    cx.notify();
                });
            });
        })
    }
}

impl Render for SearchList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.search_state.read(cx).focus_handle(cx);
        Popover::new("stock-search")
            .anchor(Anchor::TopLeft)
            .open(self.popover_open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.popover_open = *open;
                // 浮层打开:输入为空或回填态(上次回填的文本不是查询词)时展示历史;
                // 其他情况保留上次的搜索结果
                if *open {
                    let text = this.search_state.read(cx).value();
                    if text.is_empty() || this.showing_history {
                        this.show_history(cx);
                    }
                }
                cx.notify();
            }))
            .track_focus(&focus)
            .w(px(280.))
            .p_0()
            .trigger(
                Input::new(&self.search_state)
                    .prefix(LucideIcon::Search)
                    .cleanable(true)
                    .w(px(280.)),
            )
            .child(List::new(&self.list).max_h(px(320.)).w_full())
    }
}
