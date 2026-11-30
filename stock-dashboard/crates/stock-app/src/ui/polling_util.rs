use std::sync::Arc;

use async_channel::Sender;
use gpui_kit::Context;
use stock_data::PollingHandle;

use crate::bridge::DataBridge;

/// 轮询启动模板：get_fn 发起轮询（tokio 侧生产），update 在 Entity 内回填状态（UI 侧消费）。
/// update 第三参数透传 &mut Context<V>：回调里要更新子 Entity（如表格 delegate）必须有它。
pub fn spawn_polling_loop<V, T, G, F>(
    bridge: Arc<DataBridge>,
    cx: &mut Context<V>,
    get_fn: G,
    update: F,
) -> PollingHandle
where
    V: 'static,
    T: Send + 'static,
    G: Fn(Arc<DataBridge>, Sender<T>) -> PollingHandle + 'static,
    F: Fn(&mut V, T, &mut Context<V>) + 'static,
{
    let (tx, rx) = async_channel::unbounded::<T>();

    cx.spawn(async move |this, cx| {
        while let Ok(data) = rx.recv().await {
            let _ = this.update(cx, |s, cx| {
                update(s, data, cx);
                cx.notify();
            });
        }
    })
    .detach();
    let polling_handle1 = get_fn(bridge, tx);
    polling_handle1
}
