use std::sync::Arc;

use async_channel::Sender;
use gpui_kit::Context;
use stock_data::PollingHandle;

use crate::bridge::DataBridge;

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
    F: Fn(&mut V, T) + 'static,
{
    let (tx, rx) = async_channel::unbounded::<T>();

    cx.spawn(async move |this, cx| {
        while let Ok(data) = rx.recv().await {
            let _ = this.update(cx, |s, cx| {
                update(s, data);
                cx.notify();
            });
        }
    })
    .detach();
    let polling_handle1 = get_fn(bridge, tx);
    polling_handle1
}
