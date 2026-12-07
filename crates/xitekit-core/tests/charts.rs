//! Chart widgets (D78): builder output validated against the vendored schemas, the data
//! builder (time buckets, label alignment, exact figures) and what a chart refuses to send.

mod support;

use std::time::Duration;

use rust_decimal::Decimal;
use serde_json::{Value, json};
use support::{assert_valid, errors};
use xitekit_core::{
    ChartData, ChartHeight, ChartKind, ChartWidgetResponse, Currency, Dashboard, Date, Detail,
    TimeAxis, ValueFormat, Widget, XType, XUnit, YScale,
};

fn date(text: &str) -> Date {
    Date::parse(text).unwrap()
}

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("serializes")
}

fn refused<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .expect_err("must not serialize")
        .to_string()
}

fn sales() -> ChartData {
    ChartData::categories(["Mon", "Tue", "Wed"])
        .values("orders", "Orders", [12, 18, 15])
        .values("returns", "Returns", [Some(1), None, Some(2)])
}

#[test]
fn every_kind_builds_valid_widgets() {
    let widgets = vec![
        Widget::line("line", "Line", sales()).axis_labels("Day", "Orders"),
        Widget::area("area", "Area", sales()).stacked(),
        Widget::bar("bar", "Bar", sales())
            .stacked()
            .height(ChartHeight::Lg),
        Widget::bar_horizontal("bar-h", "Bars", sales()).legend(false),
        Widget::radar("radar", "Radar", sales()),
        Widget::pie(
            "pie",
            "Pie",
            ChartData::parts("share", "Share", [("A", 3), ("B", 5)]),
        ),
        Widget::donut(
            "donut",
            "Donut",
            ChartData::parts("share", "Share", [("A", Decimal::new(125, 1))])
                .color("share", "primary"),
        ),
        Widget::funnel(
            "funnel",
            "Funnel",
            ChartData::parts(
                "steps",
                "Steps",
                [("Visit", 100), ("Cart", 40), ("Paid", 12)],
            ),
        )
        .value_format(ValueFormat::number().decimals(0)),
        Widget::scatter(
            "scatter",
            "Scatter",
            ChartData::scatter().points(
                "items",
                "Items",
                [(Decimal::new(199, 1), 4), (Decimal::from(25), 0)],
            ),
        )
        .axis_labels("Price", "Stock"),
        Widget::gauge(
            "gauge",
            "Gauge",
            ChartData::gauge(Decimal::new(725, 1), 0, 100),
        )
        .value_format(ValueFormat::percent()),
        Widget::lazy_chart(
            "live",
            "Live",
            ChartKind::Line,
            "/_xk/dashboard/widgets/live",
        )
        .time_axis(XType::Datetime, XUnit::Hour)
        .refresh_every(Duration::from_secs(60)),
        Widget::bar(
            "revenue",
            "Revenue",
            ChartData::categories(["Q1"]).values("r", "Revenue", [Decimal::new(12_505, 1)]),
        )
        .value_format(ValueFormat::money(Currency::EUR))
        .description("Net of returns")
        .span(6),
    ];
    for widget in &widgets {
        let json = to_json(widget);
        assert_eq!(json["type"], "chart");
        assert_valid("dashboard", Some("chart"), &json);
    }
    let dashboard = widgets
        .into_iter()
        .fold(Dashboard::new("reports").grid(12), Dashboard::widget);
    assert_valid("dashboard", None, &to_json(&dashboard));

    let gauge = to_json(&Widget::gauge(
        "g",
        "G",
        ChartData::gauge(Decimal::new(725, 1), 0, 100),
    ));
    assert_eq!(
        gauge["data"],
        json!({"value": "72.5", "min": 0, "max": 100})
    );
    let live = to_json(
        &Widget::lazy_chart("live", "Live", ChartKind::Line, "/_xk/w/live")
            .refresh_every(Duration::from_secs(60)),
    );
    assert_eq!(live["refreshMs"], 60_000);
    assert!(live.get("data").is_none());
}

#[test]
fn time_axes_cut_even_buckets_and_fill_gaps_with_null() {
    let weeks = TimeAxis::weeks(date("2026-11-04"), date("2026-11-20"));
    assert_eq!(weeks.labels(), ["2026-11-02", "2026-11-09", "2026-11-16"]);
    let data = ChartData::over(weeks).series_at(
        "orders",
        "Orders",
        [(date("2026-11-05"), 3), (date("2026-11-20"), 7)],
    );
    let json = to_json(&Widget::bar("w", "Weekly", data));
    assert_eq!(json["xType"], "date");
    assert_eq!(json["xUnit"], "week");
    assert_eq!(json["data"]["series"][0]["values"], json!([3, null, 7]));
    assert_valid("dashboard", Some("chart"), &json);

    let quarters = TimeAxis::quarters(date("2026-02-10"), date("2026-11-30"));
    assert_eq!(
        quarters.labels(),
        ["2026-01-01", "2026-04-01", "2026-07-01", "2026-10-01"]
    );
    let months = TimeAxis::months(date("2026-11-15"), date("2027-02-01"));
    assert_eq!(
        months.labels(),
        ["2026-11-01", "2026-12-01", "2027-01-01", "2027-02-01"]
    );
    assert_eq!(
        TimeAxis::years(date("2025-06-01"), date("2026-01-01")).labels(),
        ["2025-01-01", "2026-01-01"]
    );
    assert_eq!(
        TimeAxis::days(date("2028-02-28"), date("2028-03-01")).labels(),
        ["2028-02-28", "2028-02-29", "2028-03-01"]
    );

    let hours = TimeAxis::hours("2026-12-06T22:15:00Z", "2026-12-07T01:00:00Z");
    assert_eq!(
        hours.labels(),
        [
            "2026-12-06T22:00:00Z",
            "2026-12-06T23:00:00Z",
            "2026-12-07T00:00:00Z",
            "2026-12-07T01:00:00Z"
        ]
    );
    let data = ChartData::over(hours).series_at("hits", "Hits", [("2026-12-06T23:59:59Z", 9)]);
    let json = to_json(&Widget::line("h", "Hits", data));
    assert_eq!(
        (json["xType"].clone(), json["xUnit"].clone()),
        (json!("datetime"), json!("hour"))
    );
    assert_eq!(
        json["data"]["series"][0]["values"],
        json!([null, 9, null, null])
    );
    assert_valid("dashboard", Some("chart"), &json);
}

#[test]
fn the_data_builder_never_guesses() {
    let axis = || TimeAxis::days(date("2026-12-01"), date("2026-12-03"));
    // A figure outside the axis, or two figures in one bucket: the application aggregates.
    for data in [
        ChartData::over(axis()).series_at("s", "S", [(date("2026-12-04"), 1)]),
        ChartData::over(axis()).series_at(
            "s",
            "S",
            [(date("2026-12-01"), 1), (date("2026-12-01"), 2)],
        ),
        ChartData::over(axis()).series_at("s", "S", [("2026-12-01T00:00:00Z", 1)]),
        ChartData::categories(["a", "b"]).series_by_label("s", "S", [("c", 1)]),
        ChartData::categories(["a"]).values("s", "S", [1, 2]),
        ChartData::categories(["a", "a"]).values("s", "S", [1, 2]),
        ChartData::categories(["a"])
            .values("s", "S", [1])
            .values("s", "T", [2]),
        ChartData::over(TimeAxis::days(date("2026-12-03"), date("2026-12-01"))),
        ChartData::over(TimeAxis::days(date("2020-01-01"), date("2026-01-01"))),
        ChartData::over(TimeAxis::hours("2026-12-01", "2026-12-02T00:00:00Z")),
    ] {
        refused(&Widget::line("x", "X", data));
    }
    let by_label =
        ChartData::categories(["a", "b", "c"]).series_by_label("s", "S", [("c", 3), ("a", 1)]);
    assert_eq!(
        to_json(&Widget::bar("x", "X", by_label))["data"]["series"][0]["values"],
        json!([1, null, 3])
    );
}

#[test]
fn figures_are_exact_and_safe() {
    let json = to_json(&Widget::bar(
        "x",
        "X",
        ChartData::categories(["a", "b", "c"]).values(
            "s",
            "S",
            [
                Decimal::new(1250, 1),
                Decimal::new(300, 2),
                Decimal::new(-5, 1),
            ],
        ),
    ));
    assert_eq!(json["data"]["series"][0]["values"], json!([125, 3, "-0.5"]));
    // An integer without a wire encoding fails instead of losing precision in the browser.
    let err = refused(&Widget::bar(
        "x",
        "X",
        ChartData::categories(["a"]).values("s", "S", [9_007_199_254_740_992_i64]),
    ));
    assert!(err.contains("9007199254740992"), "{err}");
    // A float is not a figure on the way in either.
    let float = json!({"type": "chart", "id": "x", "title": "X", "chart": "bar",
        "data": {"labels": ["a"], "series": [{"key": "s", "label": "S", "values": [1.5]}]}});
    assert!(serde_json::from_value::<Widget>(float).is_err());
}

#[test]
fn per_kind_rules_are_refused_on_serialize() {
    let parts = |values: Vec<i32>| {
        ChartData::categories((0..values.len()).map(|i| format!("p{i}"))).values("s", "S", values)
    };
    let cases = [
        Widget::pie("x", "X", parts(vec![1, -1])),
        Widget::donut("x", "X", parts(vec![1]).values("t", "T", [2])),
        Widget::funnel("x", "X", parts(vec![1; 51])),
        Widget::radar("x", "X", parts(vec![1, 2])),
        Widget::scatter("x", "X", sales()),
        Widget::line("x", "X", ChartData::scatter().points("p", "P", [(1, 2)])),
        Widget::gauge("x", "X", ChartData::gauge(5, 10, 1)),
        Widget::gauge("x", "X", ChartData::gauge(11, 0, 10)),
        Widget::gauge("x", "X", sales()),
        Widget::line("x", "X", ChartData::gauge(1, 0, 2)),
        Widget::pie("x", "X", parts(vec![1])).stacked(),
        Widget::pie("x", "X", parts(vec![1])).axis_labels("a", "b"),
        Widget::pie("x", "X", parts(vec![1])).time_axis(XType::Date, XUnit::Day),
        Widget::line("x", "X", sales()).time_axis(XType::Date, XUnit::Hour),
        Widget::line("x", "X", sales()).time_axis(XType::Date, XUnit::Day),
        Widget::line("x", "", sales()),
        Widget::line("x", "X", sales()).axis_labels("x".repeat(101), "y"),
        Widget::line("x", "X", sales()).value_format(ValueFormat::percent().decimals(7)),
        Widget::line(
            "x",
            "X",
            ChartData::categories(["a"]).values("s", "x".repeat(201), [1]),
        ),
        Widget::line(
            "x",
            "X",
            ChartData::categories(["x".repeat(201)]).values("s", "S", [1]),
        ),
        Widget::line(
            "x",
            "X",
            (0..21).fold(ChartData::categories(["a"]), |data, i| {
                data.values(format!("s{i}"), "S", [i])
            }),
        ),
    ];
    for widget in &cases {
        refused(widget);
    }
}

/// Values only: no markup, CSS or code travels, and lazy charts load from `/_xk/` only.
#[test]
fn charts_carry_no_code_markup_or_css() {
    for color in ["#ff0000", "red;background:url(x)", "Primary", "rgb(1,2,3)"] {
        refused(&Widget::bar("x", "X", sales().color("orders", color)));
    }
    refused(&Widget::bar("x", "X", sales().color("nope", "primary")));
    for url in [
        "https://evil.example/data",
        "//evil.example/_xk/x",
        "/_xk/x?y=1",
        "/_xk/../admin",
        "/api/data",
        "javascript:alert(1)",
    ] {
        refused(&Widget::lazy_chart("x", "X", ChartKind::Line, url));
    }
    for refresh in [
        Duration::from_secs(14),
        Duration::from_secs(3601),
        Duration::from_micros(15_000_500),
    ] {
        refused(&Widget::lazy_chart("x", "X", ChartKind::Line, "/_xk/w/x").refresh_every(refresh));
    }
    // Labels are plain text: sent as given for the renderer to escape, never interpreted.
    let markup = "<img src=x onerror=alert(1)>";
    let json = to_json(&Widget::bar(
        "x",
        markup,
        ChartData::categories([markup]).values("s", markup, [1]),
    ));
    assert_eq!(json["title"], markup);
    assert_valid("dashboard", Some("chart"), &json);
    // Formatting callbacks or style keys are unknown keys, refused on the way in.
    for (path, extra) in [
        ("", json!({"formatter": "function(v){return v}"})),
        ("", json!({"options": {"tooltip": {"formatter": "x"}}})),
        ("data", json!({"style": "color:red"})),
        ("valueFormat", json!({"pattern": "#,##0"})),
    ] {
        let mut widget =
            to_json(&Widget::bar("x", "X", sales()).value_format(ValueFormat::number()));
        let target = if path.is_empty() {
            &mut widget
        } else {
            &mut widget[path]
        };
        for (key, value) in extra.as_object().unwrap() {
            target[key] = value.clone();
        }
        assert!(
            serde_json::from_value::<Widget>(widget.clone()).is_err(),
            "{widget}"
        );
        assert!(
            !errors("dashboard", Some("chart"), &widget).is_empty(),
            "{widget}"
        );
    }
}

/// D78 item 8: a chart the actor may not see is absent, never an empty shell; an unresolved
/// `.can(..)` fails instead of leaking the figures.
#[test]
fn charts_are_absent_without_access() {
    let page = || {
        Dashboard::new("reports")
            .widget(Widget::bar("orders", "Orders", sales()))
            .widget(Widget::line("revenue", "Revenue", sales()).can("reports.revenue"))
            .widget(
                Widget::lazy_chart("live", "Live", ChartKind::Line, "/_xk/w/live")
                    .refresh_every(Duration::from_secs(30))
                    .can("reports.live"),
            )
    };
    let err = refused(&page());
    assert!(
        err.contains("reports.revenue") || err.contains("authorize"),
        "{err}"
    );

    let viewer = page().authorize(&["reports.view"][..]);
    let json = to_json(&viewer);
    let ids: Vec<&str> = json["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["orders"]);
    let text = json.to_string();
    assert!(
        !text.contains("revenue") && !text.contains("/_xk/w/live"),
        "{text}"
    );

    let admin = to_json(&page().authorize(&["reports.revenue", "reports.live"][..]));
    assert_eq!(admin["widgets"].as_array().unwrap().len(), 3);

    let detail = Detail::new("orders.show", "Order 7", "/_xk/orders", 7)
        .widget(Widget::bar("trend", "Trend", sales()).can("orders.trend"))
        .authorize(&["orders.view"][..]);
    let json = to_json(&detail);
    assert!(
        json.get("widgets")
            .is_none_or(|w| w.as_array().unwrap().is_empty()),
        "{json}"
    );
}

#[test]
fn lazy_answers_fit_their_widget() {
    let answer = ChartWidgetResponse::new(
        ChartKind::Line,
        ChartData::over(TimeAxis::days(date("2026-12-01"), date("2026-12-02"))).series_at(
            "s",
            "S",
            [(date("2026-12-02"), 4)],
        ),
    );
    let json = to_json(&answer);
    assert_eq!(
        json,
        json!({"labels": ["2026-12-01", "2026-12-02"], "series": [{"key": "s", "label": "S", "values": [null, 4]}]})
    );
    assert_valid("dashboard", Some("chartWidgetResponse"), &json);
    assert_valid(
        "dashboard",
        Some("chartWidgetResponse"),
        &to_json(&ChartWidgetResponse::new(ChartKind::Bar, ChartData::none())),
    );

    refused(&ChartWidgetResponse::new(ChartKind::Pie, sales()));
    refused(&ChartWidgetResponse::new(ChartKind::Gauge, sales()));
    refused(&ChartWidgetResponse::new(ChartKind::Line, sales()).x_type(XType::Date));
    refused(
        &ChartWidgetResponse::new(
            ChartKind::Bar,
            ChartData::categories(["2026-12-02", "2026-12-01"]).values("s", "S", [1, 2]),
        )
        .x_type(XType::Date),
    );
}

#[test]
fn empty_data_is_reported() {
    assert!(ChartData::none().is_empty(ChartKind::Bar));
    assert!(
        ChartData::categories(["a"])
            .values("s", "S", [None::<i32>])
            .is_empty(ChartKind::Line)
    );
    assert!(ChartData::parts("s", "S", [("a", 0)]).is_empty(ChartKind::Pie));
    assert!(!ChartData::parts("s", "S", [("a", 0)]).is_empty(ChartKind::Bar));
    assert!(!ChartData::gauge(0, 0, 1).is_empty(ChartKind::Gauge));
    let json = to_json(&Widget::bar("x", "X", ChartData::none()));
    assert_eq!(json["data"], json!({"series": []}));
    assert_valid("dashboard", Some("chart"), &json);
}

/// Cross-review fixes: builder misuse fails on serialize, the data's axis wins, a lazy answer
/// follows its widget's declaration, no leap second on an axis, no stray `null`.
#[test]
fn misuse_and_drift_fail_closed() {
    refused(&Widget::bar("x", "X", sales()).refresh_every(Duration::from_secs(60)));
    refused(&Widget::stat("x", "X", 1).stacked());
    refused(&Widget::lazy_table("x", "/_xk/w/x").height(ChartHeight::Lg));
    let weekly = || ChartData::over(TimeAxis::weeks(date("2026-11-02"), date("2026-11-20")));
    refused(&Widget::line("x", "X", weekly()).time_axis(XType::Date, XUnit::Day));
    let same = to_json(&Widget::line("x", "X", weekly()).time_axis(XType::Date, XUnit::Week));
    assert_eq!(same["xUnit"], "week");

    let undated = Widget::lazy_chart("x", "X", ChartKind::Line, "/_xk/w/x");
    let dated = undated.clone().time_axis(XType::Date, XUnit::Day);
    let days = || ChartData::over(TimeAxis::days(date("2026-12-01"), date("2026-12-02")));
    refused(&ChartWidgetResponse::for_widget(&undated, days()));
    to_json(&ChartWidgetResponse::for_widget(&dated, days()));
    refused(&ChartWidgetResponse::for_widget(
        &dated,
        ChartData::categories(["b", "a"]).values("s", "S", [1, 2]),
    ));
    refused(&ChartWidgetResponse::for_widget(
        &Widget::stat("x", "X", 1),
        sales(),
    ));

    let leap = json!({"type": "chart", "id": "x", "title": "X", "chart": "line", "xType": "datetime",
        "data": {"labels": ["2016-12-31T23:59:60Z"], "series": [{"key": "s", "label": "S", "values": [1]}]}});
    assert!(serde_json::from_value::<Widget>(leap).is_err());

    for broken in [
        json!({"labels": null, "series": []}),
        json!({"labels": ["a"], "series": [{"key": "s", "label": "S", "values": null}]}),
        json!({"labels": ["a"], "series": [{"key": "s", "label": "S", "color": null, "values": [1]}]}),
    ] {
        assert!(
            serde_json::from_value::<ChartWidgetResponse>(broken.clone()).is_err(),
            "{broken}"
        );
    }
    let format = json!({"type": "chart", "id": "x", "title": "X", "chart": "bar",
        "valueFormat": {"style": null}, "data": {"series": []}});
    assert!(serde_json::from_value::<Widget>(format).is_err());
    let gap = json!({"labels": ["a"], "series": [{"key": "s", "label": "S", "values": [null]}]});
    assert!(serde_json::from_value::<ChartWidgetResponse>(gap).is_ok());
}

/// D108: an unstacked line or scatter chart may pin its value axis; everything else is refused.
#[test]
fn value_axis_bounds_fit_line_and_scatter_only() {
    let percent = to_json(
        &Widget::line("x", "X", sales())
            .y_scale(YScale::Zero)
            .y_max(100),
    );
    assert_eq!(percent["yScale"], "zero");
    assert_eq!(percent["yMax"], 100);
    assert!(percent.get("yMin").is_none());
    assert_valid("dashboard", Some("chart"), &percent);

    let band = to_json(
        &Widget::line("x", "X", sales())
            .y_scale(YScale::Auto)
            .y_min(Decimal::new(405, 1))
            .y_max(45),
    );
    assert_eq!(band["yMin"], "40.5");
    assert_valid("dashboard", Some("chart"), &band);

    let points = ChartData::scatter().points("s", "S", [(1, 2), (3, 4)]);
    assert_valid(
        "dashboard",
        Some("chart"),
        &to_json(&Widget::scatter("x", "X", points).y_min(-5)),
    );
    let lazy = Widget::lazy_chart("x", "X", ChartKind::Line, "/_xk/w/x").y_max(10);
    assert_valid("dashboard", Some("chart"), &to_json(&lazy));
    let answer = to_json(&ChartWidgetResponse::for_widget(&lazy, sales()));
    assert!(answer.get("yMax").is_none());

    refused(&Widget::bar("x", "X", sales()).y_min(0));
    refused(&Widget::area("x", "X", sales()).y_scale(YScale::Zero));
    refused(&Widget::line("x", "X", sales()).stacked().y_max(10));
    refused(&Widget::line("x", "X", sales()).y_min(5).y_max(5));
    refused(&Widget::line("x", "X", sales()).y_min(6).y_max(5));
    refused(
        &Widget::line("x", "X", sales())
            .y_scale(YScale::Zero)
            .y_min(0),
    );
    refused(
        &Widget::line("x", "X", sales())
            .y_scale(YScale::Zero)
            .y_max(0),
    );
    refused(&Widget::line("x", "X", sales()).y_min(None::<i32>));
    refused(&Widget::stat("x", "X", 1).y_max(10));
    refused(
        &Widget::line("x", "X", sales())
            .y_scale(YScale::Zero)
            .y_max(Decimal::new(-5, 1)),
    );
    refused(&Widget::lazy_chart("x", "X", ChartKind::Bar, "/_xk/w/x").y_max(10));
    refused(
        &Widget::lazy_chart("x", "X", ChartKind::Line, "/_xk/w/x")
            .stacked()
            .y_min(0),
    );
    let detail = to_json(
        &Detail::new("rates.show", "Rate", "/_xk/rates", 1)
            .block(Widget::line("rate", "Rate", sales()).y_min(10).y_max(20)),
    );
    assert_eq!(detail["blocks"][0]["yMin"], 10);
    assert_valid("detail", None, &detail);

    let pinned = |extra: Value| {
        let mut chart = json!({"type": "chart", "id": "x", "title": "X", "chart": "line",
            "data": {"labels": ["a"], "series": [{"key": "s", "label": "S", "values": [1]}]}});
        chart
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        serde_json::from_value::<Widget>(chart)
    };
    assert!(pinned(json!({"yScale": "zero", "yMax": "0.5"})).is_ok());
    assert!(pinned(json!({"stacked": false, "yMin": 0})).is_ok());
    assert!(pinned(json!({"yMin": 3, "yMax": "2.5"})).is_err());
    assert!(pinned(json!({"yScale": "zero", "yMin": 0})).is_err());
    assert!(pinned(json!({"yMin": 40.5})).is_err());
    assert!(pinned(json!({"yScale": "log"})).is_err());
}
