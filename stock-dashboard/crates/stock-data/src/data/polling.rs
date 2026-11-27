use crate::common::trading_hours;
use crate::DataError;
use std::time::Duration;
use tokio::sync::watch;

/// 轮询句柄：drop 不停止任务，需调用 stop()（watch 通知）
pub struct PollingHandle {
    stop_tx: watch::Sender<bool>,
}

impl PollingHandle {
    pub fn stop(&self) {
        let _ = self.stop_tx.send(true);
    }
}

pub fn spawn_polling<T, Fut, F, G>(fetch: G, on_data: F) -> PollingHandle
where
    G: Fn() -> Fut + Send + 'static,
    T: Send + 'static,
    Fut: Future<Output = Result<T, DataError>> + Send + 'static,
    F: Fn(T) + Send + 'static,
{
    let (stop_tx, stop_rx) = watch::channel(false);

    tokio::spawn(async move {
        let mut backoff_secs = 0u64;
        loop {
            if *stop_rx.borrow() {
                return;
            }
            let phase = {
                let (t, w) = trading_hours::now_shanghai();
                trading_hours::phase(t, w)
            };

            // 周期统一收敛到 TradingPhase::poll_interval_secs：
            // 盘中/集合竞价 5s、午休 15s（对齐 web 版默认节奏）、其余 60s
            let period = if backoff_secs > 0 {
                backoff_secs
            } else {
                phase.poll_interval_secs()
            };

            match fetch().await {
                Ok(data) => {
                    backoff_secs = 0;
                    on_data(data);
                }
                Err(e) => {
                    backoff_secs = (backoff_secs * 2).max(1).min(30);
                    tracing::warn!(error = %e, backoff_secs, "polling failed");
                }
            }

            tokio::time::sleep(Duration::from_secs(period)).await;
        }
    });
    PollingHandle { stop_tx }
}
