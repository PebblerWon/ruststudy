use std::sync::Arc;
use std::time::Duration;

use gpui_kit::ParentElement as _;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::{PopoverState, h_flex};
use gpui_kit::component::label::Label;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::popover::Popover;

use gpui_kit::*;
use stock_data::common::types::SearchResult;

use crate::bridge::{self, DataBridge};
use gpui_kit::component::list::{
    List, ListDelegate, ListEvent, ListItem, ListSeparatorItem, ListState,
};
use gpui_kit::component::{ActiveTheme, IndexPath};

pub struct SearchListDelegate {
    bridge: Arc<DataBridge>,

    items: Vec<SearchResult>,
    selected_index: Option<IndexPath>,
    seq: u64,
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
                .child(
                    h_flex().gap_2().child(Label::new(item.name.clone())).child(
                        Label::new(item.code.clone()).text_color(cx.theme().muted_foreground),
                    ),
                )
        })
    }

    fn perform_search(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.seq += 1;
        let my_seq = self.seq;

        if query.is_empty() {
            self.items.clear();
            cx.notify();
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
            let stale = this.update(cx, |list, _| list.delegate().seq != my_seq);
            if stale.unwrap_or(true) {
                return;
            }

            let result = cx
                .background_spawn(async move { bridge.search_stocks(&query) })
                .await;
            // 写回。请求飞行期间又输入了？seq 不匹配，旧结果绝不覆盖新输入
            let _ = this.update_in(cx, |list, _, cx| {
                let seq = list.delegate().seq;
                if seq != my_seq {
                    return;
                }
                list.delegate_mut().items = result.unwrap_or_default();
                cx.notify();
            });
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
}

impl SearchList {
    pub fn new(bridge: Arc<DataBridge>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_state =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索股票、板块..."));

        let list = cx.new(|cx| {
            ListState::new(
                SearchListDelegate {
                    bridge: bridge.clone(),
                    items: vec![],
                    seq: 0,
                    selected_index: None,
                },
                window,
                cx,
            )
            .searchable(true)
        });
        let subscription = cx.subscribe_in(&list, window, Self::handle_list_event);
        Self {
            search_state: search_state,
            list,
            popover_open: false,
            _subscriptions: vec![subscription],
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
                    //
                }
                self.popover_open = false;
                cx.notify();
            }
            _ => (),
        }
    }
}

impl Render for SearchList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.list.read(cx).focus_handle(cx);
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
            .child(
                List::new(&self.list)
                    .search_placeholder("搜索股票、板块...")
                    .max_h(px(320.))
                    .w_full(),
            )
    }
}
