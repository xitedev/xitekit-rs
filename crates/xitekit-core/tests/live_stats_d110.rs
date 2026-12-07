//! D110: live refresh of lazy stats (`refreshMs`), only with `url`, 15 s to one hour.

mod support;

use std::time::Duration;

use serde_json::{Value, json};
use support::assert_valid;
use xitekit_core::{Detail, Widget};

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("serializes")
}

#[test]
fn lazy_stats_refresh_within_bounds() {
    let live = Widget::lazy_stat("queue", "Queue depth", "/_xk/w/queue")
        .refresh_every(Duration::from_secs(30));
    let json = to_json(&live);
    assert_eq!(json["refreshMs"], 30_000);
    assert_valid("dashboard", Some("stat"), &json);
    for bound in [15, 3600] {
        let stat =
            Widget::lazy_stat("q", "Q", "/_xk/w/q").refresh_every(Duration::from_secs(bound));
        assert_valid("dashboard", Some("stat"), &to_json(&stat));
    }
    let detail = to_json(
        &Detail::new("orders.show", "Order 7", "/_xk/orders", 7).block(
            Widget::lazy_stat("q", "Q", "/_xk/orders/7/widgets/q")
                .refresh_every(Duration::from_secs(60)),
        ),
    );
    assert_eq!(detail["blocks"][0]["refreshMs"], 60_000);
    assert_valid("detail", None, &detail);

    for refused in [
        Widget::lazy_stat("q", "Q", "/_xk/w/q").refresh_every(Duration::from_secs(14)),
        Widget::lazy_stat("q", "Q", "/_xk/w/q").refresh_every(Duration::from_secs(3601)),
        Widget::lazy_stat("q", "Q", "/_xk/w/q").refresh_every(Duration::from_micros(15_000_500)),
        Widget::stat("q", "Q", 1).refresh_every(Duration::from_secs(30)),
        Widget::lazy_table("t", "/_xk/w/t").refresh_every(Duration::from_secs(30)),
    ] {
        assert!(serde_json::to_value(&refused).is_err());
    }

    let read = |extra: Value| {
        let mut stat = json!({"type": "stat", "id": "q", "label": "Q"});
        stat.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        serde_json::from_value::<Widget>(stat)
    };
    assert!(read(json!({"url": "/_xk/w/q", "refreshMs": 15000})).is_ok());
    assert!(read(json!({"url": "/_xk/w/q", "refreshMs": 14999})).is_err());
    assert!(read(json!({"url": "/_xk/w/q", "refreshMs": 15000.5})).is_err());
    assert!(read(json!({"url": "/_xk/w/q", "refreshMs": null})).is_err());
    assert!(read(json!({"value": 1, "refreshMs": 15000})).is_err());
}
