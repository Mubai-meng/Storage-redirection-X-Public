// CursorWindow 查询层过滤：供 MediaProvider Java Hook 按重定向规则改写 MediaStore 查询结果

mod rewrite;
mod types;

pub(crate) use rewrite::{
    access_mode_for_caller, finish_cursor_query, prepare_cursor_query,
    resolve_redirect_target_for_caller, rewrite_cursor_storage_path_for_caller,
    rewrite_prepared_cursor_storage_path,
};
