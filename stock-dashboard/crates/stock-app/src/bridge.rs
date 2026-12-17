use std::sync::Arc;
use stock_data::{
    DataError, DetailQuote, EastmoneyClient, Kline, PollingHandle, StockBoard, TencentClient,
    TimeLine,
    common::types::SearchResult,
    data::eastmoney::{BoardsType, KlinePeriod},
    spawn_polling,
};

use crate::models::NorthDeal;

pub struct DataBridge {
    rt: tokio::runtime::Runtime,
    pub client: Arc<EastmoneyClient>,
    /// 行情快照走腾讯（qt.gtimg）：push2 的 WAF 随机断连，见 stock-data/data/tencent.rs
    tencent: Arc<TencentClient>,
}

impl DataBridge {
    pub fn new() -> anyhow::Result<Self> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;

        let client = Arc::new(EastmoneyClient::new()?);
        let tencent = Arc::new(TencentClient::new()?);

        Ok(Self {
            rt,
            client,
            tencent,
        })
    }

    /// 一次性请求：在 gpui 后台线程阻塞驱动 tokio future。
    /// ⚠️ 只允许在 cx.background_spawn 里调用，严禁在 UI（foreground）线程调用。
    pub fn block_on<F: Future>(&self, fut: F) -> F::Output {
        self.rt.block_on(fut)
    }

    /// 启动轮询：任务跑在 tokio runtime 内，结果经 tx 推给 UI。
    /// 返回句柄由 UI 侧保存（窗口关闭/退出时 stop）。
    pub fn start_polling_market_snapshot(
        &self,
        tx: async_channel::Sender<stock_data::MarketSnapshot>,
    ) -> PollingHandle {
        let client = self.client.clone();
        let tencent = self.tencent.clone();
        // spawn_polling 内部 tokio::spawn，必须在 runtime 上下文里调用
        // 数据源：腾讯批量行情（每批 500 只 × 12 批 ≈ 1-2s，替代东财 push2
        // clist 分页的 12.5s/轮且不受 WAF 坏窗口影响，契约见 tencent.rs）。
        // 代码列表走东财 linkdiary（24h 内存缓存，仅首轮实际请求一次）
        self.rt.block_on(async move {
            spawn_polling(
                move || {
                    let client = client.clone();
                    let tencent = tencent.clone();
                    async move {
                        let codes = client.get_all_a_codes().await?;
                        tencent.market_snapshot(&codes).await
                    }
                },
                move |snapshot| {
                    let _ = tx.try_send(snapshot);
                },
            )
        })
    }

    /// 启动轮询：任务跑在 tokio runtime 内，结果经 tx 推给 UI。
    /// 返回句柄由 UI 侧保存（窗口关闭/退出时 stop）。
    /// 数据源：腾讯 qt.gtimg（web 版同源；push2 随机断连后切换，
    /// 契约见 stock-data/data/tencent.rs。IndexQuote 模型不变，UI 层零改动）
    pub fn start_polling_index_quotes(
        &self,
        tx: async_channel::Sender<Vec<stock_data::IndexQuote>>,
    ) -> PollingHandle {
        let tencent = self.tencent.clone();
        // spawn_polling 内部 tokio::spawn，必须在 runtime 上下文里调用

        self.rt.block_on(async move {
            spawn_polling(
                move || {
                    let tencent = tencent.clone();
                    async move { tencent.index_quotes().await }
                },
                move |data| {
                    let _ = tx.try_send(data);
                },
            )
        })
    }

    /// 启动轮询：查询市场行情
    pub fn start_polling_market_fund_flow(
        &self,
        tx: async_channel::Sender<stock_data::MarketFundFlow>,
    ) -> PollingHandle {
        let client = self.client.clone();
        // spawn_polling 内部 tokio::spawn，必须在 runtime 上下文里调用

        self.rt.block_on(async move {
            spawn_polling(
                move || {
                    let client = client.clone();
                    async move { client.get_market_fund_flow().await }
                },
                move |data| {
                    let _ = tx.try_send(data);
                },
            )
        })
    }
    /// 启动轮询：查询市场行情
    pub fn start_polling_northbound_summary(
        &self,
        tx: async_channel::Sender<Vec<stock_data::NorthboundSummary>>,
    ) -> PollingHandle {
        let client = self.client.clone();
        // spawn_polling 内部 tokio::spawn，必须在 runtime 上下文里调用

        self.rt.block_on(async move {
            spawn_polling(
                move || {
                    let client = client.clone();
                    async move { client.northbound_summary().await }
                },
                move |data| {
                    let _ = tx.try_send(data);
                },
            )
        })
    }

    /// 启动轮询：查询市场行业板块
    pub fn start_polling_industry_board(
        &self,
        tx: async_channel::Sender<Vec<stock_data::StockBoard>>,
    ) -> PollingHandle {
        let client = self.client.clone();
        // spawn_polling 内部 tokio::spawn，必须在 runtime 上下文里调用

        self.rt.block_on(async move {
            spawn_polling(
                move || {
                    let client = client.clone();
                    async move { client.get_stock_industry_board().await }
                },
                move |data| {
                    let _ = tx.try_send(data);
                },
            )
        })
    }

    /// 启动轮询：查询市场概念板块
    pub fn start_polling_concept_board(
        &self,
        tx: async_channel::Sender<Vec<stock_data::StockBoard>>,
    ) -> PollingHandle {
        let client = self.client.clone();
        // spawn_polling 内部 tokio::spawn，必须在 runtime 上下文里调用

        self.rt.block_on(async move {
            spawn_polling(
                move || {
                    let client = client.clone();
                    async move { client.get_stock_concept_board().await }
                },
                move |data| {
                    let _ = tx.try_send(data);
                },
            )
        })
    }

    pub fn fetch_north_deal(&self, tx: async_channel::Sender<NorthDeal>) -> Result<(), DataError> {
        let client = self.client.clone();
        self.rt.block_on(async move {
            let sg = client
                .northbound_history(stock_data::MutualType::Sg, 1)
                .await?;
            let sz = client
                .northbound_history(stock_data::MutualType::Sz, 1)
                .await?;
            if sg.is_empty() || sz.is_empty() {
                return Err(DataError::Api("northbound_history 空数据".into()));
            }

            tx.try_send(NorthDeal {
                total_wan: sg[0].deal_amt + sz[0].deal_amt,
                date: sg[0].date,
            })
            .map_err(|err| DataError::ProcessError(err.to_string()))
        })
    }

    pub fn start_polling_quote_detail(
        &self,
        secid: String,
        tx: async_channel::Sender<DetailQuote>,
    ) -> PollingHandle {
        let client = self.client.clone();

        self.rt.block_on(async move {
            spawn_polling(
                move || {
                    let client = client.clone();
                    let secid = secid.clone();
                    async move { client.quote_detail(&secid).await }
                },
                move |data| {
                    let _ = tx.try_send(data);
                },
            )
        })
    }

    pub fn start_polling_quote_timeline(
        &self,
        secid: String,
        tx: async_channel::Sender<TimeLine>,
    ) -> PollingHandle {
        let client = self.client.clone();
        self.rt.block_on(async move {
            spawn_polling(
                move || {
                    let client = client.clone();
                    let secid = secid.clone();
                    async move { client.quote_timeline(&secid).await }
                },
                move |data| {
                    let _ = tx.try_send(data);
                },
            )
        })
    }

    pub fn search_stocks(&self, keyword: &str) -> Result<Vec<SearchResult>, DataError> {
        self.rt
            .block_on(async { self.tencent.search(keyword).await })
    }

    pub fn start_polling_boards_list(
        &self,
        boards_type: BoardsType,
        tx: async_channel::Sender<Vec<StockBoard>>,
    ) -> PollingHandle {
        let client = self.client.clone();

        self.rt.block_on(async move {
            spawn_polling(
                move || {
                    let client = client.clone();
                    async move { client.get_board_list(boards_type).await }
                },
                move |data| {
                    let _ = tx.try_send(data);
                },
            )
        })
    }

    /// 真 IO 在 tokio runtime 内执行（reqwest future 需要 tokio reactor 驱动，
    /// gpui executor 上直接 poll 会 panic）；本 future 仅等待 JoinHandle，
    /// 无 tokio 上下文也能安全 poll。
    pub async fn get_board_daily_kline(&self, code: String) -> Result<Vec<Kline>, DataError> {
        let client = self.client.clone();
        self.rt
            .spawn(async move { client.get_board_kline(&code, KlinePeriod::DAILY).await })
            .await
            .map_err(|e| DataError::ProcessError(format!("kline 后台任务异常: {e}")))?
    }
}
