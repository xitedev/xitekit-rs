//! Flow blocks (`detail.schema.json#/$defs/flowBlock`, D228): a graph of steps on a detail
//! page — nodes in optional lanes joined by directed edges, laid out by the renderer.
//!
//! Text only: titles, values, drawer rows and edge labels are server-formatted plain text the
//! renderer escapes; links are same-origin [`LocalHref`]s; colors are tokens. A node gates with
//! `.can(..)` / `.visible_if(..)` like every entry: a hidden node is absent and so are its
//! edges (the builder never joins its neighbours in its place), and a lane left without a
//! visible node is not sent.
//!
//! ```
//! use xitekit_core::{Detail, FlowBlock, FlowEdge, FlowLane, FlowNode, FlowState, Page};
//!
//! let flow = FlowBlock::new("decision", "Decision path")
//!     .lane(FlowLane::new("inputs", "Inputs"))
//!     .lane(FlowLane::new("result", "Result"))
//!     .node(FlowNode::new("market", "Market price").lane("inputs").value("Median", "100.00"))
//!     .node(FlowNode::new("secret", "Internal rule").lane("inputs").can("rules.view"))
//!     .node(
//!         FlowNode::new("price", "Recommended price")
//!             .lane("result")
//!             .state(FlowState::Changed)
//!             .drawer_row("Rounding", "-0.25"),
//!     )
//!     .edge(FlowEdge::new("market", "price").label("median"))
//!     .edge(FlowEdge::new("secret", "price"));
//! let detail = Detail::new("admin.items.show", "Alpha Widget", "/_xk/items/12", 12)
//!     .block(flow)
//!     .authorize(&["items.view"][..]);
//! let json = serde_json::to_value(Page::detail(detail)).unwrap();
//! let block = &json["schema"]["blocks"][0];
//! assert_eq!(block["nodes"].as_array().unwrap().len(), 2, "the hidden node is absent");
//! assert_eq!(block["edges"].as_array().unwrap().len(), 1, "and so is its edge");
//! ```

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::access::{Gate, Permissions, gate_builders};
use crate::chart::ChartHeight;
use crate::common::{Badge, LocalHref, is_icon, is_identifier};
use crate::detail::{InvalidDetail, check_plain, invalid};
use crate::serde_util::wire_enum;

/// Most nodes of a flow block.
pub const MAX_FLOW_NODES: usize = 200;
/// Most edges of a flow block.
pub const MAX_FLOW_EDGES: usize = 400;
/// Most lanes of a flow block.
pub const MAX_FLOW_LANES: usize = 20;
/// Most drawer rows in one flow block, over all its nodes.
pub const MAX_FLOW_DRAWER_ROWS: usize = 1000;

const MAX_NODE_VALUES: usize = 8;
const MAX_NODE_BADGES: usize = 4;
const MAX_DRAWER_ROWS: usize = 50;
const MAX_TITLE: usize = 120;
const MAX_LABEL: usize = 80;
const MAX_TEXT: usize = 500;

wire_enum! {
    /// The diff state of a node or an edge against a compared graph (`state`).
    pub enum FlowState {
        /// Unchanged (the default).
        Normal = "normal",
        /// Changed.
        Changed = "changed",
        /// Only in this graph.
        Added = "added",
        /// Only in the compared graph; drawn struck through.
        Removed = "removed",
    }
}

wire_enum! {
    /// The main direction of the layout (`direction`).
    pub enum FlowDirection {
        /// Left to right, lanes as rows (the default).
        Right = "right",
        /// Top to bottom, lanes as columns.
        Down = "down",
    }
}

/// A swimlane (`$defs/flowLane`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct FlowLane {
    /// Identifier, unique in the block.
    pub id: String,
    /// Title, 1 to 80 characters.
    pub title: String,
}

impl FlowLane {
    /// Lane `id` titled `title`.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
        }
    }
}

/// A labelled, server-formatted value (`$defs/flowValue`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct FlowValue {
    /// Label, 1 to 80 characters.
    pub label: String,
    /// Text, at most 500 characters.
    pub text: String,
}

impl FlowValue {
    /// `label`: `text`.
    pub fn new(label: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            text: text.into(),
        }
    }
}

/// The side panel of a node (`$defs/flowDrawer`): text rows.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct FlowDrawer {
    /// Title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// 1 to 50 rows.
    pub rows: Vec<FlowValue>,
}

/// One step (`$defs/flowNode`).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct FlowNode {
    /// Identifier, unique in the block.
    pub id: String,
    /// The lane it sits in.
    pub lane: Option<String>,
    /// Title, 1 to 120 characters.
    pub title: String,
    /// Icon token.
    pub icon: Option<String>,
    /// Up to 4 badges.
    pub badges: Vec<Badge>,
    /// Up to 8 values.
    pub values: Vec<FlowValue>,
    /// Diff state.
    pub state: Option<FlowState>,
    /// A same-origin page; never with a drawer.
    pub href: Option<LocalHref>,
    /// A side panel; never with a link.
    pub drawer: Option<FlowDrawer>,
    gate: Gate,
}

gate_builders!(FlowNode);

impl FlowNode {
    /// Node `id` titled `title`.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            lane: None,
            title: title.into(),
            icon: None,
            badges: Vec::new(),
            values: Vec::new(),
            state: None,
            href: None,
            drawer: None,
            gate: Gate::default(),
        }
    }

    /// The lane it sits in (every node has one once the block has lanes).
    #[must_use]
    pub fn lane(mut self, lane: impl Into<String>) -> Self {
        self.lane = Some(lane.into());
        self
    }

    /// Icon token.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// One more badge (at most 4).
    #[must_use]
    pub fn badge(mut self, badge: Badge) -> Self {
        self.badges.push(badge);
        self
    }

    /// One more value (at most 8), already formatted for the actor.
    #[must_use]
    pub fn value(mut self, label: impl Into<String>, text: impl Into<String>) -> Self {
        self.values.push(FlowValue::new(label, text));
        self
    }

    /// Diff state.
    #[must_use]
    pub fn state(mut self, state: FlowState) -> Self {
        self.state = Some(state);
        self
    }

    /// A same-origin page the node leads to.
    #[must_use]
    pub fn href(mut self, href: LocalHref) -> Self {
        self.href = Some(href);
        self
    }

    /// The drawer's title.
    #[must_use]
    pub fn drawer_title(mut self, title: impl Into<String>) -> Self {
        self.drawer.get_or_insert_with(FlowDrawer::default).title = Some(title.into());
        self
    }

    /// One more drawer row (at most 50).
    #[must_use]
    pub fn drawer_row(mut self, label: impl Into<String>, text: impl Into<String>) -> Self {
        self.drawer
            .get_or_insert_with(FlowDrawer::default)
            .rows
            .push(FlowValue::new(label, text));
        self
    }

    fn check(&self, block: &str, lanes: &BTreeSet<&str>) -> Result<(), InvalidDetail> {
        let what = format!("{block} node `{}`", self.id);
        if !is_identifier(&self.id) {
            return Err(invalid(format!("{what}: not an identifier")));
        }
        check_text(&format!("{what} title"), &self.title, 1, MAX_TITLE)?;
        match &self.lane {
            Some(lane) if !lanes.contains(lane.as_str()) => {
                return Err(invalid(format!("{what} names no lane `{lane}`")));
            }
            None if !lanes.is_empty() => {
                return Err(invalid(format!(
                    "{what} has no lane while the block has lanes"
                )));
            }
            _ => {}
        }
        if let Some(icon) = self.icon.as_deref().filter(|icon| !is_icon(icon)) {
            return Err(invalid(format!(
                "{what}: `{}` is not an icon",
                icon.escape_debug()
            )));
        }
        if self.badges.len() > MAX_NODE_BADGES || self.values.len() > MAX_NODE_VALUES {
            return Err(invalid(format!(
                "{what}: at most {MAX_NODE_BADGES} badges and {MAX_NODE_VALUES} values"
            )));
        }
        self.values
            .iter()
            .try_for_each(|value| check_value(&what, value))?;
        if let Some(drawer) = &self.drawer {
            if self.href.is_some() {
                return Err(invalid(format!("{what} has both a link and a drawer")));
            }
            if drawer.rows.is_empty() || drawer.rows.len() > MAX_DRAWER_ROWS {
                return Err(invalid(format!(
                    "{what}: a drawer has 1 to {MAX_DRAWER_ROWS} rows"
                )));
            }
            if let Some(title) = &drawer.title {
                check_text(&format!("{what} drawer title"), title, 1, MAX_TITLE)?;
            }
            drawer
                .rows
                .iter()
                .try_for_each(|row| check_value(&what, row))?;
        }
        if let Some(href) = &self.href {
            crate::common::check_local_href(href.as_str())
                .map_err(|error| invalid(format!("{what}: {error}")))?;
        }
        Ok(())
    }
}

/// A directed edge (`$defs/flowEdge`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct FlowEdge {
    /// The node it leaves.
    pub from: String,
    /// The node it enters.
    pub to: String,
    /// Label, 1 to 80 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Diff state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<FlowState>,
}

impl FlowEdge {
    /// An edge from node `from` to node `to`.
    pub fn new(from: impl Into<String>, to: impl Into<String>) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
            label: None,
            state: None,
        }
    }

    /// Label.
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Diff state.
    #[must_use]
    pub fn state(mut self, state: FlowState) -> Self {
        self.state = Some(state);
        self
    }
}

/// `flow`: a graph of steps (D228).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct FlowBlock {
    /// Identifier, unique among the page's blocks.
    pub id: String,
    /// Title, the graph's accessible name (not empty).
    pub title: String,
    /// Description.
    pub description: Option<String>,
    /// Grid columns the block covers.
    pub span: Option<u8>,
    /// Layout direction.
    pub direction: Option<FlowDirection>,
    /// Plot height.
    pub height: Option<ChartHeight>,
    /// Lanes in display order.
    pub lanes: Vec<FlowLane>,
    /// Nodes.
    pub nodes: Vec<FlowNode>,
    /// Edges.
    pub edges: Vec<FlowEdge>,
    pub(crate) gate: Gate,
}

gate_builders!(FlowBlock);

impl FlowBlock {
    /// An empty graph `id` titled `title`; add nodes with [`node`](Self::node).
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            span: None,
            direction: None,
            height: None,
            lanes: Vec::new(),
            nodes: Vec::new(),
            edges: Vec::new(),
            gate: Gate::default(),
        }
    }

    /// Description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Grid columns the block covers (at most `grid.cols`); the full row without it.
    #[must_use]
    pub fn span(mut self, span: u8) -> Self {
        self.span = Some(span);
        self
    }

    /// Layout direction.
    #[must_use]
    pub fn direction(mut self, direction: FlowDirection) -> Self {
        self.direction = Some(direction);
        self
    }

    /// Plot height.
    #[must_use]
    pub fn height(mut self, height: ChartHeight) -> Self {
        self.height = Some(height);
        self
    }

    /// One more lane.
    #[must_use]
    pub fn lane(mut self, lane: FlowLane) -> Self {
        self.lanes.push(lane);
        self
    }

    /// One more node.
    #[must_use]
    pub fn node(mut self, node: FlowNode) -> Self {
        self.nodes.push(node);
        self
    }

    /// One more edge; it goes out only while both its nodes do.
    #[must_use]
    pub fn edge(mut self, edge: FlowEdge) -> Self {
        self.edges.push(edge);
        self
    }

    pub(crate) fn authorize<P: Permissions + ?Sized>(&mut self, permissions: &P) {
        self.gate.authorize(permissions);
        for node in &mut self.nodes {
            node.gate.authorize(permissions);
        }
    }

    /// The visible graph: nodes, the lanes they use and the edges between them; `None` with
    /// no visible node.
    pub(crate) fn sent(&self) -> Result<Option<SentFlow<'_>>, InvalidDetail> {
        self.as_read().check_structure()?;
        let declared: BTreeSet<&str> = self.nodes.iter().map(|node| node.id.as_str()).collect();
        if let Some(edge) = self.edges.iter().find(|edge| {
            !declared.contains(edge.from.as_str()) || !declared.contains(edge.to.as_str())
        }) {
            return Err(invalid(format!(
                "flow block `{}`: an edge from `{}` to `{}` names no node",
                self.id, edge.from, edge.to
            )));
        }
        let mut nodes = Vec::new();
        for node in &self.nodes {
            if node
                .gate
                .check()
                .map_err(|error| invalid(error.to_string()))?
            {
                nodes.push(node);
            }
        }
        if nodes.is_empty() {
            return Ok(None);
        }
        let ids: BTreeSet<&str> = nodes.iter().map(|node| node.id.as_str()).collect();
        let used: BTreeSet<&str> = nodes
            .iter()
            .filter_map(|node| node.lane.as_deref())
            .collect();
        Ok(Some(SentFlow {
            block: self,
            lanes: self
                .lanes
                .iter()
                .filter(|lane| used.contains(lane.id.as_str()))
                .collect(),
            nodes,
            edges: self
                .edges
                .iter()
                .filter(|edge| ids.contains(edge.from.as_str()) && ids.contains(edge.to.as_str()))
                .collect(),
        }))
    }

    /// Everything, as read.
    pub(crate) fn as_read(&self) -> SentFlow<'_> {
        SentFlow {
            block: self,
            lanes: self.lanes.iter().collect(),
            nodes: self.nodes.iter().collect(),
            edges: self.edges.iter().collect(),
        }
    }
}

/// A flow block as it goes out.
#[derive(Debug)]
pub(crate) struct SentFlow<'a> {
    pub(crate) block: &'a FlowBlock,
    lanes: Vec<&'a FlowLane>,
    nodes: Vec<&'a FlowNode>,
    edges: Vec<&'a FlowEdge>,
}

impl SentFlow<'_> {
    /// Ids, lanes and lane membership of every declared node, so a mistake fails for every
    /// actor, not only for the one who sees the offending node.
    fn check_structure(&self) -> Result<(), InvalidDetail> {
        let what = format!("flow block `{}`", self.block.id);
        if self.lanes.len() > MAX_FLOW_LANES || self.nodes.len() > MAX_FLOW_NODES {
            return Err(invalid(format!(
                "{what}: at most {MAX_FLOW_NODES} nodes and {MAX_FLOW_LANES} lanes"
            )));
        }
        let mut lanes = BTreeSet::new();
        for lane in &self.lanes {
            if !is_identifier(&lane.id) || !lanes.insert(lane.id.as_str()) {
                return Err(invalid(format!(
                    "{what}: lane id `{}` is not unique",
                    lane.id
                )));
            }
            check_text(&format!("{what} lane title"), &lane.title, 1, MAX_LABEL)?;
        }
        let mut nodes = BTreeSet::new();
        for node in &self.nodes {
            if !is_identifier(&node.id) || !nodes.insert(node.id.as_str()) {
                return Err(invalid(format!(
                    "{what}: node id `{}` is not unique",
                    node.id
                )));
            }
            match &node.lane {
                Some(lane) if !lanes.contains(lane.as_str()) => {
                    return Err(invalid(format!(
                        "{what} node `{}` names no lane `{lane}`",
                        node.id
                    )));
                }
                None if !lanes.is_empty() => {
                    return Err(invalid(format!(
                        "{what} node `{}` has no lane while the block has lanes",
                        node.id
                    )));
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(crate) fn check(&self) -> Result<(), InvalidDetail> {
        self.check_structure()?;
        let block = &self.block;
        let what = format!("flow block `{}`", block.id);
        if !is_identifier(&block.id) {
            return Err(invalid(format!("{what}: not an identifier")));
        }
        check_text(&format!("{what} title"), &block.title, 1, usize::MAX)?;
        check_plain(&format!("{what} description"), block.description.as_ref())?;
        if self.lanes.len() > MAX_FLOW_LANES
            || self.nodes.is_empty()
            || self.nodes.len() > MAX_FLOW_NODES
            || self.edges.len() > MAX_FLOW_EDGES
        {
            return Err(invalid(format!(
                "{what}: 1 to {MAX_FLOW_NODES} nodes, at most {MAX_FLOW_LANES} lanes and \
                 {MAX_FLOW_EDGES} edges"
            )));
        }
        let mut lanes = BTreeSet::new();
        for lane in &self.lanes {
            if !is_identifier(&lane.id) || !lanes.insert(lane.id.as_str()) {
                return Err(invalid(format!(
                    "{what}: lane id `{}` is not unique",
                    lane.id
                )));
            }
            check_text(&format!("{what} lane title"), &lane.title, 1, MAX_LABEL)?;
        }
        let mut nodes = BTreeSet::new();
        let mut rows = 0;
        for node in &self.nodes {
            if !nodes.insert(node.id.as_str()) {
                return Err(invalid(format!(
                    "{what}: node id `{}` is not unique",
                    node.id
                )));
            }
            node.check(&what, &lanes)?;
            rows += node.drawer.as_ref().map_or(0, |drawer| drawer.rows.len());
        }
        if rows > MAX_FLOW_DRAWER_ROWS {
            return Err(invalid(format!(
                "{what}: {rows} drawer rows, at most {MAX_FLOW_DRAWER_ROWS}"
            )));
        }
        let mut pairs = BTreeSet::new();
        for edge in &self.edges {
            if !nodes.contains(edge.from.as_str()) || !nodes.contains(edge.to.as_str()) {
                return Err(invalid(format!(
                    "{what}: an edge from `{}` to `{}` names no node",
                    edge.from, edge.to
                )));
            }
            if edge.from == edge.to {
                return Err(invalid(format!(
                    "{what}: an edge joins `{}` to itself",
                    edge.from
                )));
            }
            if !pairs.insert((edge.from.as_str(), edge.to.as_str())) {
                return Err(invalid(format!(
                    "{what}: more than one edge from `{}` to `{}`",
                    edge.from, edge.to
                )));
            }
            if let Some(label) = &edge.label {
                check_text(&format!("{what} edge label"), label, 1, MAX_LABEL)?;
            }
        }
        Ok(())
    }
}

impl Serialize for SentFlow<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let block = self.block;
        FlowOut {
            block_type: "flow",
            id: &block.id,
            title: &block.title,
            description: block.description.as_ref(),
            span: block.span,
            direction: block.direction,
            height: block.height,
            lanes: (!self.lanes.is_empty()).then_some(&self.lanes),
            nodes: self.nodes.iter().map(|node| NodeOut::from(*node)).collect(),
            edges: (!self.edges.is_empty()).then_some(&self.edges),
        }
        .serialize(serializer)
    }
}

#[derive(Serialize)]
struct FlowOut<'a> {
    #[serde(rename = "type")]
    block_type: &'static str,
    id: &'a str,
    title: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    span: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    direction: Option<FlowDirection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    height: Option<ChartHeight>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lanes: Option<&'a Vec<&'a FlowLane>>,
    nodes: Vec<NodeOut<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    edges: Option<&'a Vec<&'a FlowEdge>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeOut<'a> {
    id: std::borrow::Cow<'a, str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lane: Option<std::borrow::Cow<'a, str>>,
    title: std::borrow::Cow<'a, str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    icon: Option<std::borrow::Cow<'a, str>>,
    #[serde(default, skip_serializing_if = "<[Badge]>::is_empty")]
    badges: std::borrow::Cow<'a, [Badge]>,
    #[serde(default, skip_serializing_if = "<[FlowValue]>::is_empty")]
    values: std::borrow::Cow<'a, [FlowValue]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    state: Option<FlowState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    href: Option<std::borrow::Cow<'a, LocalHref>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    drawer: Option<std::borrow::Cow<'a, FlowDrawer>>,
}

impl<'a> From<&'a FlowNode> for NodeOut<'a> {
    fn from(node: &'a FlowNode) -> Self {
        use std::borrow::Cow::Borrowed;
        Self {
            id: Borrowed(&node.id),
            lane: node.lane.as_deref().map(Borrowed),
            title: Borrowed(&node.title),
            icon: node.icon.as_deref().map(Borrowed),
            badges: Borrowed(&node.badges),
            values: Borrowed(&node.values),
            state: node.state,
            href: node.href.as_ref().map(Borrowed),
            drawer: node.drawer.as_ref().map(Borrowed),
        }
    }
}

/// The block as read (`type` already removed).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FlowWire {
    id: String,
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    span: Option<u8>,
    #[serde(default)]
    direction: Option<FlowDirection>,
    #[serde(default)]
    height: Option<ChartHeight>,
    #[serde(default)]
    lanes: Option<Vec<FlowLane>>,
    nodes: Vec<NodeOut<'static>>,
    #[serde(default)]
    edges: Vec<FlowEdge>,
}

impl FlowWire {
    /// `lanes`, when sent, holds at least one lane.
    pub(crate) fn into_block(self) -> Result<FlowBlock, InvalidDetail> {
        if self.lanes.as_ref().is_some_and(Vec::is_empty) {
            return Err(invalid(format!(
                "flow block `{}`: `lanes` is not empty",
                self.id
            )));
        }
        Ok(self.into())
    }
}

impl From<FlowWire> for FlowBlock {
    fn from(wire: FlowWire) -> Self {
        Self {
            id: wire.id,
            title: wire.title,
            description: wire.description,
            span: wire.span,
            direction: wire.direction,
            height: wire.height,
            lanes: wire.lanes.unwrap_or_default(),
            nodes: wire
                .nodes
                .into_iter()
                .map(|node| FlowNode {
                    id: node.id.into_owned(),
                    lane: node.lane.map(std::borrow::Cow::into_owned),
                    title: node.title.into_owned(),
                    icon: node.icon.map(std::borrow::Cow::into_owned),
                    badges: node.badges.into_owned(),
                    values: node.values.into_owned(),
                    state: node.state,
                    href: node.href.map(std::borrow::Cow::into_owned),
                    drawer: node.drawer.map(std::borrow::Cow::into_owned),
                    gate: Gate::default(),
                })
                .collect(),
            edges: wire.edges,
            gate: Gate::default(),
        }
    }
}

fn check_text(what: &str, text: &str, min: usize, max: usize) -> Result<(), InvalidDetail> {
    let count = text.chars().count();
    if count < min || count > max.min(crate::common::MAX_PLAIN_TEXT) {
        return Err(invalid(format!(
            "{what} is plain text of {min} to {max} characters"
        )));
    }
    Ok(())
}

fn check_value(what: &str, value: &FlowValue) -> Result<(), InvalidDetail> {
    check_text(&format!("{what} value label"), &value.label, 1, MAX_LABEL)?;
    check_text(&format!("{what} value text"), &value.text, 0, MAX_TEXT)
}
