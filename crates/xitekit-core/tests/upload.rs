//! D69: the upload field rules, the value a server sends, and display names.

use serde_json::json;
use xitekit_core::{
    Command, CommandKind, CommandScope, Field, FileItem, FileValue, Form, Mask, Media,
    upload_file_name,
};

#[test]
fn upload_fields_keep_to_d69() {
    assert!(
        Field::media_gallery("photos", "photos")
            .max_files(5)
            .problem()
            .is_none()
    );
    assert!(
        Field::file("docs", [".pdf"])
            .multiple()
            .max_files(5)
            .problem()
            .is_none()
    );
    assert!(Field::text("title").max_files(2).problem().is_some());
    let mut masked = Field::file("scan", ["image/*"]).readonly_unless(false);
    masked.masked = Some(true);
    masked.mask = Some(Mask::phone(2));
    assert!(masked.problem().is_some());
    let two = [Media::new(1, "/m/1.png"), Media::new(2, "/m/2.png")];
    assert!(
        Field::file("cover", ["image/*"])
            .existing(two.clone())
            .problem()
            .is_some()
    );
    assert!(
        Field::file("cover", ["image/*"])
            .multiple()
            .existing(two)
            .problem()
            .is_none()
    );
}

#[test]
fn the_starting_value_lists_existing_ids() {
    let gallery = Field::media_gallery("photos", "photos")
        .existing([Media::new(7, "/m/7.png"), Media::new("a1", "/m/a1.png")]);
    assert_eq!(
        serde_json::to_value(FileValue::existing(&gallery)).unwrap(),
        json!([{"id": 7}, {"id": "a1"}])
    );
    let single = Field::file("cover", ["image/*"]);
    assert_eq!(
        serde_json::to_value(FileValue::existing(&single)).unwrap(),
        json!(null)
    );
    let single = single.existing([Media::new(3, "/m/3.png")]);
    assert_eq!(
        serde_json::to_value(FileValue::existing(&single)).unwrap(),
        json!({"id": 3})
    );
}

#[test]
fn display_names_are_base_names() {
    assert_eq!(upload_file_name("a/b\\c.txt").as_deref(), Some("c.txt"));
    assert_eq!(
        upload_file_name("bell\u{7}.txt").as_deref(),
        Some("bell.txt")
    );
    assert_eq!(upload_file_name("...").as_deref(), None);
    assert_eq!(
        upload_file_name(&"x".repeat(300)).map(|name| name.len()),
        Some(255)
    );
}

#[test]
fn sent_values_fail_closed() {
    let twice = FileValue::List(vec![FileItem::kept(7), FileItem::kept("7")]);
    assert!(serde_json::to_value(&twice).is_err());

    let gallery = Field::media_gallery("photos", "photos").existing([Media::new(7, "/m/7.png")]);
    let form = Form::new("item", "/_xk/form/item").field(gallery);
    let mut kept = form.clone();
    kept.values.insert("photos".into(), json!([{"id": "7"}]));
    assert!(serde_json::to_value(&kept).is_ok());
    let mut stranger = form;
    stranger.values.insert("photos".into(), json!([{"id": 9}]));
    assert!(serde_json::to_value(&stranger).is_err());

    let bulk = Command::new("import", CommandScope::Bulk, CommandKind::Action)
        .icon("i-lucide-circle")
        .fields([Field::file("sheet", [".csv"])]);
    assert!(serde_json::to_value(&bulk).is_err());
}
