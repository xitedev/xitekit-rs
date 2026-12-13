//! D228: the flow detail block and the waterfall chart, as the builders meet them.

use rust_decimal::Decimal;
use serde_json::json;
use xitekit_core::{
    ChartData, ChartWidgetResponse, Detail, FlowBlock, FlowEdge, FlowLane, FlowNode, FlowState,
    LocalHref, Page, WaterfallStep, Widget,
};

fn detail(block: impl Into<xitekit_core::DetailBlock>) -> Detail {
    Detail::new("admin.items.show", "Alpha Widget", "/_xk/items/12", 12).block(block)
}

fn sent(detail: Detail) -> Result<serde_json::Value, serde_json::Error> {
    serde_json::to_value(Page::detail(detail.authorize(&["items.view"][..])))
}

fn graph() -> FlowBlock {
    FlowBlock::new("decision", "Decision path")
        .lane(FlowLane::new("inputs", "Inputs"))
        .lane(FlowLane::new("rules", "Rules"))
        .lane(FlowLane::new("result", "Result"))
        .node(
            FlowNode::new("market", "Market price")
                .lane("inputs")
                .icon("i-lucide-store")
                .value("Median", "100.00")
                .drawer_title("Offers used")
                .drawer_row("Seller A", "98.00"),
        )
        .node(
            FlowNode::new("rule", "Hidden rule")
                .lane("rules")
                .can("rules.view"),
        )
        .node(
            FlowNode::new("price", "Recommended price")
                .lane("result")
                .state(FlowState::Changed)
                .href(LocalHref::new("/rules/7")),
        )
        .edge(FlowEdge::new("market", "rule"))
        .edge(FlowEdge::new("rule", "price").label("applied"))
        .edge(FlowEdge::new("market", "price").state(FlowState::Added))
}

#[test]
fn a_hidden_node_takes_its_edges_and_its_lane_along() {
    let json = sent(detail(graph())).unwrap();
    let block = &json["schema"]["blocks"][0];
    assert_eq!(block["type"], "flow");
    assert_eq!(block["title"], "Decision path");
    let nodes: Vec<&str> = block["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["id"].as_str().unwrap())
        .collect();
    assert_eq!(nodes, ["market", "price"]);
    assert_eq!(
        block["edges"],
        json!([{"from": "market", "to": "price", "state": "added"}])
    );
    assert_eq!(
        block["lanes"],
        json!([{"id": "inputs", "title": "Inputs"}, {"id": "result", "title": "Result"}])
    );
    assert_eq!(block["nodes"][0]["drawer"]["rows"][0]["text"], "98.00");
    assert_eq!(block["nodes"][1]["href"], "/rules/7");
}

#[test]
fn a_graph_without_a_visible_node_is_left_out() {
    let only_hidden = FlowBlock::new("decision", "Decision path")
        .node(FlowNode::new("rule", "Hidden rule").can("rules.view"));
    let json = sent(detail(only_hidden)).unwrap();
    assert_eq!(json["schema"]["blocks"], json!([]));
}

#[test]
fn a_broken_graph_fails_to_serialize() {
    let cases: Vec<(&str, FlowBlock)> = vec![
        (
            "duplicate node",
            graph().node(FlowNode::new("market", "Again").lane("inputs")),
        ),
        (
            "unknown lane",
            graph().node(FlowNode::new("x", "X").lane("outputs")),
        ),
        ("no lane", graph().node(FlowNode::new("x", "X"))),
        (
            "edge to nothing",
            graph().edge(FlowEdge::new("market", "nowhere")),
        ),
        ("self edge", graph().edge(FlowEdge::new("price", "price"))),
        (
            "two edges one way",
            graph().edge(FlowEdge::new("market", "price")),
        ),
        (
            "link and drawer",
            graph().node(
                FlowNode::new("x", "X")
                    .lane("inputs")
                    .href(LocalHref::new("/x"))
                    .drawer_row("a", "b"),
            ),
        ),
        (
            "empty title",
            FlowBlock::new("decision", "").node(FlowNode::new("a", "A")),
        ),
        (
            "too many drawer rows",
            (0..21).fold(FlowBlock::new("decision", "Big"), |block, n| {
                block.node(
                    (0..50).fold(FlowNode::new(format!("n{n}"), "N"), |node, r| {
                        node.drawer_row(format!("row {r}"), "x")
                    }),
                )
            }),
        ),
    ];
    for (name, block) in cases {
        assert!(sent(detail(block)).is_err(), "{name}");
    }
}

#[test]
fn a_flow_block_reads_back() {
    let json = sent(detail(graph())).unwrap();
    let page: Page = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(serde_json::to_value(&page).unwrap(), json);
}

#[test]
fn a_waterfall_computes_its_totals_exactly() {
    let data = ChartData::waterfall(
        "price",
        "Price",
        [
            WaterfallStep::change("Base", Decimal::new(100, 0)),
            WaterfallStep::change("Brand", Decimal::new(125, 1)),
            WaterfallStep::change("Condition", Decimal::new(-825, 2)),
            WaterfallStep::total("Subtotal"),
            WaterfallStep::change("Rounding", Decimal::new(-25, 2)),
            WaterfallStep::total("Result"),
        ],
    );
    let json = serde_json::to_value(Widget::waterfall("steps", "Price steps", data)).unwrap();
    assert_eq!(json["chart"], "waterfall");
    assert_eq!(
        json["data"]["series"][0]["values"],
        json!([100, "12.5", "-8.25", "104.25", "-0.25", 104])
    );
    assert_eq!(json["data"]["totals"], json!([3, 5]));
}

#[test]
fn a_wrong_waterfall_fails() {
    let wrong_total = json!({
        "labels": ["a", "b", "Total"],
        "series": [{"key": "k", "label": "K", "values": [1, "0.5", 2]}],
        "totals": [2]
    });
    assert!(serde_json::from_value::<ChartWidgetResponse>(wrong_total).is_err());
    let unsorted = json!({
        "labels": ["a", "Sub", "Total"],
        "series": [{"key": "k", "label": "K", "values": [1, 1, 1]}],
        "totals": [2, 1]
    });
    assert!(serde_json::from_value::<ChartWidgetResponse>(unsorted).is_err());
    let on_bar = Widget::bar(
        "b",
        "Bar",
        ChartData::waterfall(
            "k",
            "K",
            [
                WaterfallStep::change("a", Decimal::ONE),
                WaterfallStep::total("t"),
            ],
        ),
    );
    assert!(serde_json::to_value(on_bar).is_err());
    let gap = Widget::waterfall(
        "w",
        "W",
        ChartData::categories(["a", "b"]).values("k", "K", [Some(Decimal::ONE), None]),
    );
    assert!(serde_json::to_value(gap).is_err());
}

#[test]
fn a_mistake_in_a_hidden_node_fails_for_every_actor() {
    let hidden_twin = graph().node(
        FlowNode::new("price", "Twin")
            .lane("result")
            .can("rules.view"),
    );
    assert!(
        sent(detail(hidden_twin)).is_err(),
        "a hidden node repeats a visible id"
    );
    let laneless = FlowBlock::new("decision", "Decision path")
        .lane(FlowLane::new("rules", "Rules"))
        .node(FlowNode::new("a", "A"))
        .node(FlowNode::new("b", "B").lane("rules").can("rules.view"));
    assert!(
        sent(detail(laneless)).is_err(),
        "a visible node without a lane"
    );
}

#[test]
fn texts_and_counts_are_capped() {
    let long = |n: usize| "x".repeat(n);
    let cases: Vec<(&str, FlowBlock)> = vec![
        (
            "node title",
            FlowBlock::new("d", "D").node(FlowNode::new("a", long(121))),
        ),
        (
            "lane title",
            FlowBlock::new("d", "D")
                .lane(FlowLane::new("l", long(81)))
                .node(FlowNode::new("a", "A").lane("l")),
        ),
        (
            "value text",
            FlowBlock::new("d", "D").node(FlowNode::new("a", "A").value("v", long(501))),
        ),
        (
            "nine values",
            FlowBlock::new("d", "D").node((0..9).fold(FlowNode::new("a", "A"), |n, k| {
                n.value(format!("v{k}"), "x")
            })),
        ),
        (
            "51 drawer rows",
            FlowBlock::new("d", "D").node((0..51).fold(FlowNode::new("a", "A"), |n, k| {
                n.drawer_row(format!("r{k}"), "x")
            })),
        ),
        (
            "201 nodes",
            (0..201).fold(FlowBlock::new("d", "D"), |b, k| {
                b.node(FlowNode::new(format!("n{k}"), "N"))
            }),
        ),
    ];
    for (name, block) in cases {
        assert!(sent(detail(block)).is_err(), "{name}");
    }
}

#[test]
fn a_flow_block_with_a_null_or_no_lanes_is_not_read() {
    let json = sent(detail(graph())).unwrap();
    for (pointer, value) in [
        ("/schema/blocks/0/nodes/1/href", serde_json::Value::Null),
        ("/schema/blocks/0/edges/0/label", serde_json::Value::Null),
        ("/schema/blocks/0/lanes", json!([])),
    ] {
        let mut page = json.clone();
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        page.pointer_mut(parent)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert(key.into(), value);
        assert!(serde_json::from_value::<Page>(page).is_err(), "{pointer}");
    }
}
