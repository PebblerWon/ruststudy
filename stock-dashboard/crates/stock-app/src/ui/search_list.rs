use std::sync::Arc;
use std::time::Duration;

use gpui_kit::ParentElement as _;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::h_flex;
use gpui_kit::base::input::{InputBaseState, InputEvent, InputMode};
use gpui_kit::component::label::Label;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::popover::Popover;

use gpui_kit::*;
use stock_data::common::types::{SearchResult, SearchResultType};

use crate::bridge::DataBridge;
use gpui_kit::component::list::{List, ListDelegate, ListEvent, ListItem, ListState};
use gpui_kit::component::{ActiveTheme, IndexPath};

pub struct SearchListDelegate {
    items: Vec<SearchResult>,
    selected_index: Option<IndexPath>,
}

impl ListDelegate for SearchListDelegate {
    type Item = ListItem;

    fn items_count(&self, _section: usize, _cx: &App) -> usize {
        self.items.len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        self.items.get(ix.row).map(|item| {
            ListItem::new(ix)
                .selected(Some(ix) == self.selected_index)
                .text_xs()
                .child(
                    h_flex()
                        .justify_between()
                        .gap_2()
                        .child(Label::new(item.name.clone()))
                        .child(
                            Label::new(item.code.clone()).text_color(cx.theme().muted_foreground),
                        ),
                )
        })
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
    /// 必须持有：Subscription 被 drop 即退订，Confirm 事件就再也收不到了
    _subscriptions: Vec<Subscription>,
    seq: u64,
    bridge: Arc<DataBridge>,
    on_navigate: Box<dyn Fn(&SearchResult, &mut Window, &mut App)>,
}

impl SearchList {
    pub fn new<F>(
        bridge: Arc<DataBridge>,
        on_navigate: F,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self
    where
        F: Fn(&SearchResult, &mut Window, &mut App) + 'static,
    {
        let search_state =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索股票、板块..."));

        let list = cx.new(|cx| {
            ListState::new(
                SearchListDelegate {
                    items: vec![],
                    selected_index: None,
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
            _subscriptions: vec![subscription, input_subscription],
            seq: 0,
            bridge: bridge.clone(),
            on_navigate: Box::new(on_navigate),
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
                if let Some(r) = self.list.read(cx).delegate().items.get(ix.row).cloned() {
                    (self.on_navigate)(&r, window, cx);
                    // 回填选中项。set_value 是程序化写入：库契约保证写入期间
                    // emit_events=false，不 emit InputEvent::Change，所以
                    // handle_input_event 收不到事件、不会触发 perform_search，
                    // 不需要任何防循环标志（gpui-base input/base/state.rs L1093）
                    self.search_state.update(cx, |state, cx| {
                        state.set_value(format!("{} ({})", r.name, r.code), window, cx);
                    });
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
                self.perform_search(&text, window, cx).detach();
            }
            _ => (),
        }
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
            self.list.update(cx, |list, cx| {
                list.delegate_mut().items.clear();
                cx.notify();
            });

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
                    a.delegate_mut().items = result
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|s| {
                            s.category.as_ref().is_some_and(|c| {
                                *c == SearchResultType::Stock || *c == SearchResultType::Index
                            })
                        })
                        .collect();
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
