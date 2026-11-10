//! Notes, bookmarks and file metadata only; binary upload/download stays on the web API.
use super::*;

fn kind() -> Value {
    choices(&["note", "file", "bookmark"])
}

fn data() -> Value {
    object(
        json!({
            "title":{"type":"string","maxLength":256},
            "collection":{"type":"string","maxLength":128},
            "tags":{"type":"array","maxItems":32,"uniqueItems":true,"items":{"type":"string","maxLength":64}},
            "links":{"type":"array","maxItems":32,"uniqueItems":true,"items":object(json!({"kind":choices(&["todo","project","event","finance","mail","material"]),"id":id()}), &["kind","id"])},
            "content":{"type":"string","maxLength":65536,"description":"笔记正文或文件／书签备注，最多64KiB UTF-8；不是本地文件路径或二进制。"},
            "url":nullable(json!({"type":"string","maxLength":4096})),
            "file":nullable(object(json!({"hash":{"type":"string","pattern":"^[0-9a-f]{64}$"},"bytes":integer(0,33_554_432),"filename":{"type":"string","maxLength":255},"content_type":{"type":"string","maxLength":255}}), &["hash","bytes","filename","content_type"]))
        }),
        &[
            "title",
            "collection",
            "tags",
            "links",
            "content",
            "url",
            "file",
        ],
    )
}

fn snapshot() -> Value {
    object(
        json!({"id":id(),"kind":kind(),"version":integer(1,i64::MAX),"deleted":{"type":"boolean"},"data":nullable(data())}),
        &["id", "kind", "version", "deleted", "data"],
    )
}

pub(super) fn add_tools(c: &mut Catalog) {
    add(
        c,
        "material_list",
        "分页搜索资料，可按种类、集合、标签及关键词组合筛选；has_more 时继续 next_after。仅返回笔记、书签及文件元数据，不读取二进制。",
        false,
        object(
            json!({"kind":kind(),"collection":string(),"tag":string(),"q":string(),"after":id(),"limit":integer(1,100)}),
            &[],
        ),
    );
    add(
        c,
        "material_get",
        "读取一项资料的完整正文／元数据和当前版本；已删除项返回永久墓碑，文件只返回已上传BLOB的引用。",
        false,
        object(json!({"id":id()}), &["id"]),
    );
    write(
        c,
        "material_create",
        "创建笔记、书签或引用已上传字节的文件。data所有字段必填：note的url/file为空；bookmark仅url非空；file仅file非空。无任意本地文件或二进制上传能力。",
        json!({"kind":kind(),"data":data()}),
        &["kind", "data"],
        false,
        true,
    );
    write(
        c,
        "material_update",
        "按共同版本完整替换资料data，所有data字段必填，种类不可改变；正文、集合、标签和关联均由用户明确决定。",
        json!({"data":data()}),
        &["data"],
        false,
        false,
    );
    write(
        c,
        "material_delete",
        "明确删除资料并永久保留墓碑和历史文件内容，不删除其他关联目标。",
        json!({}),
        &[],
        true,
        false,
    );
}

pub(super) fn success(name: &str, writes: bool) -> Value {
    if writes || name == "material_get" {
        object(
            json!({"material":snapshot(),"sequence":integer(0,i64::MAX)}),
            &["material", "sequence"],
        )
    } else {
        object(
            json!({"items":{"type":"array","items":snapshot()},"next_after":nullable(id()),"has_more":{"type":"boolean"},"sequence":integer(0,i64::MAX)}),
            &["items", "next_after", "has_more", "sequence"],
        )
    }
}
