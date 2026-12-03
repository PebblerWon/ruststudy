use std::{env::home_dir, io::Error, path::PathBuf};

use serde_json::{from_str, to_string_pretty};
use std::fs::{create_dir_all, read_to_string};
use stock_data::common::types::SearchResult;

/// 搜索历史保留条数上限:超出后丢弃列表尾部(最旧)的条目
const SEARCH_HISTORY_MAX: usize = 20;

pub struct LocalStore {
    store_data_dir: PathBuf,
}

impl LocalStore {
    pub fn new() -> Result<Self, Error> {
        let home_dir = home_dir();
        match home_dir {
            Some(home_dir) => {
                let store_data_dir = home_dir.join(".stock_dashboard");
                if !store_data_dir.exists() {
                    create_dir_all(&store_data_dir)?;
                }
                Ok(LocalStore {
                    store_data_dir: store_data_dir,
                })
            }
            None => Err(Error::new(std::io::ErrorKind::NotFound, "找不到根目录")),
        }
    }

    pub fn get_search_history_file_path(&self) -> PathBuf {
        let path = &self.store_data_dir;
        let search_history_path = path.join("search_history");
        search_history_path
    }
    pub fn load_search_history(&self) -> Result<Vec<SearchResult>, Error> {
        let search_history_path = self.get_search_history_file_path();
        if search_history_path.exists() {
            let str = read_to_string(&search_history_path)?;
            let res: Vec<SearchResult> = from_str(&str)?;
            Ok(res)
        } else {
            Ok(vec![])
        }
    }

    /// 追加一条历史:置顶去重(最近使用优先,展示顺序即使用顺序),
    /// 再截断到 SEARCH_HISTORY_MAX 条。
    pub fn append_search_history(&self, item: SearchResult) -> Result<(), Error> {
        let search_history_path = self.get_search_history_file_path();
        let mut old_history = self.load_search_history()?;
        old_history.retain(|i| i.code != item.code);
        old_history.insert(0, item);
        old_history.truncate(SEARCH_HISTORY_MAX);
        let new_str = to_string_pretty(&old_history)?;
        std::fs::write(&search_history_path, &new_str)?;
        Ok(())
    }

    /// 清空全部搜索历史:写入空数组(文件保留,load 返回空)。
    /// 写空数组而非删文件/空字符串:幂等、无 NotFound 分支、
    /// load_search_history 的 from_str 能正常解析为空 vec。
    pub fn clear_search_history(&self) -> Result<(), Error> {
        let path = self.get_search_history_file_path();
        std::fs::write(&path, "[]")?;
        Ok(())
    }
}
