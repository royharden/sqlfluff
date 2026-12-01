//! The reflow sequence (Python's `ReflowSequence.from_root`): depth map,
//! per-block layout config and the block/point elements, built over the arena.
//!
//! Reflow rules build on this sequence; LT01 consumes it for spacing checks.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use sqlfluffrs_parser::{Arena, NodeId};

/// `[sqlfluff:layout:type:<type>]` for one segment type.
#[derive(Default, Clone)]
pub(crate) struct ReflowTypeConfig {
    pub spacing_before: Option<String>,
    pub spacing_after: Option<String>,
    pub spacing_within: Option<String>,
    pub line_position: Option<String>,
    pub keyword_line_position: Option<String>,
    pub keyword_line_position_exclusions: Option<String>,
}

pub(crate) struct ReflowConfig {
    pub(crate) types: HashMap<String, ReflowTypeConfig>,
}

impl ReflowConfig {
    pub(crate) fn from_layout(layout: HashMap<String, HashMap<String, String>>) -> Self {
        let types = layout
            .into_iter()
            .map(|(seg_type, mut cfg)| {
                let mut take = |k: &str| cfg.remove(k).filter(|v| !v.is_empty());
                let tc = ReflowTypeConfig {
                    spacing_before: take("spacing_before"),
                    spacing_after: take("spacing_after"),
                    spacing_within: take("spacing_within"),
                    line_position: take("line_position"),
                    keyword_line_position: take("keyword_line_position"),
                    keyword_line_position_exclusions: take("keyword_line_position_exclusions"),
                };
                (seg_type, tc)
            })
            .collect();
        ReflowConfig { types }
    }
}

/// Python's `BlockConfig`.
#[derive(Clone)]
pub(crate) struct ReflowBlockConfig {
    pub(crate) spacing_before: String,
    pub(crate) spacing_after: String,
    pub(crate) spacing_within: Option<String>,
    pub(crate) line_position: Option<String>,
    pub(crate) keyword_line_position: Option<String>,
    pub(crate) keyword_line_position_exclusions: Vec<String>,
}

impl Default for ReflowBlockConfig {
    fn default() -> Self {
        ReflowBlockConfig {
            spacing_before: "single".into(),
            spacing_after: "single".into(),
            spacing_within: None,
            line_position: None,
            keyword_line_position: None,
            keyword_line_position_exclusions: Vec::new(),
        }
    }
}

impl ReflowBlockConfig {
    /// `BlockConfig.incorporate(config=...)`.
    fn incorporate(&mut self, c: &ReflowTypeConfig) {
        if let Some(v) = &c.spacing_before {
            self.spacing_before.clone_from(v);
        }
        if let Some(v) = &c.spacing_after {
            self.spacing_after.clone_from(v);
        }
        if c.spacing_within.is_some() {
            self.spacing_within.clone_from(&c.spacing_within);
        }
        if c.line_position.is_some() {
            self.line_position.clone_from(&c.line_position);
        }
        if c.keyword_line_position.is_some() {
            self.keyword_line_position
                .clone_from(&c.keyword_line_position);
        }
        if let Some(v) = &c.keyword_line_position_exclusions {
            self.keyword_line_position_exclusions = v
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PositionType {
    None,
    Solo,
    Start,
    End,
}

/// Python's `StackPosition`.
#[derive(Clone, Copy)]
pub(crate) struct StackPosition {
    pub(crate) idx: u32,
    pub(crate) len: u32,
    pub(crate) ty: PositionType,
}

/// Python's `DepthInfo`. `positions[i]` is the position, within `stack[i]`,
/// of the child on the path to this raw. Siblings share `stack`.
#[derive(Clone)]
pub(crate) struct DepthInfo {
    pub(crate) stack: Rc<[NodeId]>,
    pub(crate) stack_class_types: Rc<[Arc<Vec<String>>]>,
    pub(crate) positions: Rc<[StackPosition]>,
}

#[derive(Clone)]
pub(crate) struct ReflowBlock {
    pub(crate) segment: NodeId,
    pub(crate) config: ReflowBlockConfig,
    pub(crate) depth_info: DepthInfo,
    /// (stack index, value) for each ancestor that configures it.
    pub(crate) stack_spacing_configs: Vec<(u32, String)>,
    pub(crate) line_position_configs: Vec<(u32, String)>,
    pub(crate) keyword_line_position_configs: Vec<(u32, String)>,
    pub(crate) keyword_line_position_exclusions_configs: Vec<(u32, Vec<String>)>,
}

#[derive(Clone)]
pub(crate) struct ReflowPoint {
    pub(crate) segments: Vec<NodeId>,
    pub(crate) impulse: i32,
    pub(crate) trough: i32,
    pub(crate) implicit_indents: Vec<i32>,
}

#[derive(Clone)]
pub(crate) enum ReflowElement {
    Block(Box<ReflowBlock>),
    Point(ReflowPoint),
}

pub(crate) struct ReflowSequence {
    pub(crate) elements: Vec<ReflowElement>,
    /// Depth info for every raw, in raw order (Python's `DepthMap`).
    pub(crate) depth_map: Vec<(NodeId, DepthInfo)>,
}

struct ReflowBuilder<'a> {
    arena: &'a Arena,
    config: &'a ReflowConfig,
    code: HashMap<NodeId, bool>,
    /// Python's `get_parent_block_config` cache, per ancestor node.
    parent_cfg: HashMap<NodeId, Option<Rc<ReflowBlockConfig>>>,
    depth_map: Vec<(NodeId, DepthInfo)>,
}

struct WalkFrame {
    node: NodeId,
    stack: Rc<[NodeId]>,
    class_types: Rc<[Arc<Vec<String>>]>,
    positions: Rc<[StackPosition]>,
    first_code: Option<usize>,
    last_code: Option<usize>,
    n_code: usize,
    next_child: usize,
}

impl<'a> ReflowBuilder<'a> {
    /// `is_code`, memoised (the arena recomputes it for containers).
    fn is_code(&mut self, id: NodeId) -> bool {
        if let Some(&c) = self.code.get(&id) {
            return c;
        }

        let mut pending = vec![(id, false)];
        while let Some((node, visited)) = pending.pop() {
            if self.code.contains_key(&node) {
                continue;
            }
            let kids = self.arena.children(node);
            if kids.is_empty() {
                self.code.insert(node, self.arena.is_code(node));
            } else if visited {
                let any_code = kids
                    .iter()
                    .any(|child| self.code.get(child).copied().unwrap_or(false));
                self.code.insert(node, any_code);
            } else {
                pending.push((node, true));
                pending.extend(kids.iter().rev().map(|&child| (child, false)));
            }
        }
        self.code.get(&id).copied().unwrap_or(false)
    }

    fn walk_frame(
        &mut self,
        node: NodeId,
        stack: Rc<[NodeId]>,
        class_types: Rc<[Arc<Vec<String>>]>,
        positions: Rc<[StackPosition]>,
    ) -> WalkFrame {
        let mut first_code = None;
        let mut last_code = None;
        let mut n_code = 0;
        for (i, &child) in self.arena.children(node).iter().enumerate() {
            if self.is_code(child) {
                n_code += 1;
                first_code.get_or_insert(i);
                last_code = Some(i);
            }
        }
        WalkFrame {
            node,
            stack,
            class_types,
            positions,
            first_code,
            last_code,
            n_code,
            next_child: 0,
        }
    }

    /// `DepthMap.from_parent`.
    fn walk(
        &mut self,
        node: NodeId,
        stack: Rc<[NodeId]>,
        class_types: Rc<[Arc<Vec<String>>]>,
        positions: Rc<[StackPosition]>,
    ) {
        let mut frames = vec![self.walk_frame(node, stack, class_types, positions)];
        while let Some(frame) = frames.last_mut() {
            let kids = self.arena.children(frame.node);
            if frame.next_child >= kids.len() {
                frames.pop();
                continue;
            }

            let i = frame.next_child;
            frame.next_child += 1;
            let child = kids[i];
            let ty = if frame.n_code == 1 {
                PositionType::Solo
            } else if Some(i) == frame.first_code {
                PositionType::Start
            } else if Some(i) == frame.last_code {
                PositionType::End
            } else {
                PositionType::None
            };
            let child_positions: Rc<[StackPosition]> = frame
                .positions
                .iter()
                .copied()
                .chain(std::iter::once(StackPosition {
                    idx: i as u32,
                    len: kids.len() as u32,
                    ty,
                }))
                .collect();
            let stack = frame.stack.clone();
            let class_types = frame.class_types.clone();

            if self.arena.children(child).is_empty() {
                self.depth_map.push((
                    child,
                    DepthInfo {
                        stack,
                        stack_class_types: class_types,
                        positions: child_positions,
                    },
                ));
            } else {
                let child_stack: Rc<[NodeId]> = stack
                    .iter()
                    .copied()
                    .chain(std::iter::once(child))
                    .collect();
                let child_ct: Rc<[Arc<Vec<String>>]> = class_types
                    .iter()
                    .cloned()
                    .chain(std::iter::once(self.arena.class_types(child)))
                    .collect();
                let child_frame = self.walk_frame(child, child_stack, child_ct, child_positions);
                frames.push(child_frame);
            }
        }
    }

    /// `ReflowConfig.get_parent_block_config`: `None` when nothing is configured.
    fn parent_block_config(
        &mut self,
        node: NodeId,
        class_types: &[String],
    ) -> Option<Rc<ReflowBlockConfig>> {
        if let Some(c) = self.parent_cfg.get(&node) {
            return c.clone();
        }
        let mut cfg: Option<ReflowBlockConfig> = None;
        for t in class_types {
            if let Some(tc) = self.config.types.get(t) {
                cfg.get_or_insert_with(ReflowBlockConfig::default)
                    .incorporate(tc);
            }
        }
        let cfg = cfg.map(Rc::new);
        self.parent_cfg.insert(node, cfg.clone());
        cfg
    }

    /// `ReflowBlock.from_config`.
    fn block(&mut self, seg: NodeId, depth_info: DepthInfo) -> ReflowBlock {
        let types = &self.config.types;
        // `ReflowConfig.get_block_config`.
        let mut config = ReflowBlockConfig::default();
        let (mut parent_start, mut parent_end) = (true, true);
        for i in (0..depth_info.stack.len()).rev() {
            let ty = depth_info.positions[i].ty;
            if !matches!(ty, PositionType::Solo | PositionType::Start) {
                parent_start = false;
            }
            if !matches!(ty, PositionType::Solo | PositionType::End) {
                parent_end = false;
            }
            if !(parent_start || parent_end) {
                break;
            }
            for t in depth_info.stack_class_types[i].iter() {
                if let Some(tc) = types.get(t) {
                    if parent_start {
                        if let Some(v) = &tc.spacing_before {
                            config.spacing_before.clone_from(v);
                        }
                    }
                    if parent_end {
                        if let Some(v) = &tc.spacing_after {
                            config.spacing_after.clone_from(v);
                        }
                    }
                }
            }
        }
        for t in self.arena.class_types(seg).iter() {
            if let Some(tc) = types.get(t) {
                config.incorporate(tc);
            }
        }

        let mut block = ReflowBlock {
            segment: seg,
            config,
            stack_spacing_configs: Vec::new(),
            line_position_configs: Vec::new(),
            keyword_line_position_configs: Vec::new(),
            keyword_line_position_exclusions_configs: Vec::new(),
            depth_info,
        };
        for i in 0..block.depth_info.stack.len() {
            let node = block.depth_info.stack[i];
            let ct = block.depth_info.stack_class_types[i].clone();
            let Some(cfg) = self.parent_block_config(node, &ct) else {
                continue;
            };
            let i = i as u32;
            if let Some(v) = &cfg.spacing_within {
                block.stack_spacing_configs.push((i, v.clone()));
            }
            if let Some(v) = &cfg.line_position {
                block.line_position_configs.push((i, v.clone()));
            }
            if let Some(v) = &cfg.keyword_line_position {
                block.keyword_line_position_configs.push((i, v.clone()));
            }
            if !cfg.keyword_line_position_exclusions.is_empty() {
                block
                    .keyword_line_position_exclusions_configs
                    .push((i, cfg.keyword_line_position_exclusions.clone()));
            }
        }
        block
    }
}

/// `ReflowPoint._generate_indent_stats`.
fn point(arena: &Arena, segments: Vec<NodeId>) -> ReflowPoint {
    let (mut trough, mut sum, mut implicit) = (0, 0, Vec::new());
    for &seg in &segments {
        if let Some(is_implicit) = arena.is_implicit(seg) {
            sum += if arena.is_type(seg, "dedent") { -1 } else { 1 };
            if is_implicit {
                implicit.push(sum);
            }
        }
        if sum < trough {
            trough = sum;
        }
    }
    ReflowPoint {
        segments,
        impulse: sum,
        trough,
        implicit_indents: implicit,
    }
}

/// Is this raw point-like: whitespace, newline, indent, or a literal
/// placeholder that consumed only whitespace.
fn is_point_segment(arena: &Arena, seg: NodeId) -> bool {
    if arena.is_type(seg, "whitespace")
        || arena.is_type(seg, "newline")
        || arena.is_type(seg, "indent")
    {
        return true;
    }
    match arena.source_str(seg) {
        Some(src) if arena.block_type(seg).as_deref() == Some("literal") => {
            !src.is_empty() && src.chars().all(py_isspace)
        }
        _ => false,
    }
}

/// Python's `str.isspace` for one char: Rust's `White_Space` plus the
/// information separators U+001C to U+001F.
fn py_isspace(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `ReflowSequence.from_root`.
pub(crate) fn build(arena: &Arena, config: &ReflowConfig) -> ReflowSequence {
    let root = arena.root();
    let mut b = ReflowBuilder {
        arena,
        config,
        code: HashMap::new(),
        parent_cfg: HashMap::new(),
        depth_map: Vec::new(),
    };
    let stack: Rc<[NodeId]> = Rc::from(vec![root]);
    let class_types: Rc<[Arc<Vec<String>>]> = Rc::from(vec![arena.class_types(root)]);
    b.walk(root, stack, class_types, Rc::from([]));

    // `_elements_from_raw_segments`.
    let depth_map = std::mem::take(&mut b.depth_map);
    let mut elements = Vec::with_capacity(depth_map.len());
    let mut buff: Vec<NodeId> = Vec::new();
    for (seg, depth_info) in &depth_map {
        if is_point_segment(arena, *seg) {
            buff.push(*seg);
            continue;
        }
        if !elements.is_empty() || !buff.is_empty() {
            elements.push(ReflowElement::Point(point(
                arena,
                std::mem::take(&mut buff),
            )));
        }
        elements.push(ReflowElement::Block(Box::new(
            b.block(*seg, depth_info.clone()),
        )));
    }
    if !buff.is_empty() {
        elements.push(ReflowElement::Point(point(arena, buff)));
    }
    ReflowSequence {
        elements,
        depth_map,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlfluffrs_parser::parser::{Node, RawSegmentKwargs};

    fn raw(segment_type: &str, raw: &str) -> Node {
        Node::new_raw(
            format!("{segment_type}Segment"),
            segment_type.to_string(),
            raw.to_string(),
            None,
            vec![segment_type.to_string()],
            RawSegmentKwargs::default(),
        )
    }

    #[test]
    fn build_matches_python_sequence_shape() {
        let select = Node::Segment {
            segment_class: "SelectStatementSegment".into(),
            segment_type: Some("select_statement".into()),
            pos_marker: None,
            class_types: vec!["select_statement".to_string(), "statement".to_string()],
            children: vec![
                raw("keyword", "SELECT"),
                raw("whitespace", " "),
                raw("naked_identifier", "foo"),
            ],
        };
        let tree = Node::Segment {
            segment_class: "FileSegment".into(),
            segment_type: Some("file".into()),
            pos_marker: None,
            class_types: vec!["file".to_string(), "base".to_string()],
            children: vec![raw("whitespace", "\n"), select, raw("newline", "\n")],
        };
        let arena = Arena::from_node(&tree);
        let config = ReflowConfig::from_layout(HashMap::from([(
            "select_statement".to_string(),
            HashMap::from([
                ("spacing_before".to_string(), "touch".to_string()),
                ("spacing_after".to_string(), "touch:inline".to_string()),
            ]),
        )]));

        let sequence = build(&arena, &config);

        assert_eq!(sequence.elements.len(), 5);
        assert_eq!(sequence.depth_map.len(), 5);
        let leading = match sequence.elements.first() {
            Some(ReflowElement::Point(point)) => point,
            _ => panic!("expected leading point"),
        };
        assert_eq!(leading.segments.len(), 1);
        assert_eq!((leading.impulse, leading.trough), (0, 0));
        assert!(leading.implicit_indents.is_empty());
        assert!(matches!(
            sequence.elements.last(),
            Some(ReflowElement::Point(_))
        ));

        let first = match &sequence.elements[1] {
            ReflowElement::Block(block) => block,
            ReflowElement::Point(_) => panic!("expected leading select block"),
        };
        assert_eq!(arena.raw(first.segment), "SELECT");
        assert_eq!(first.config.spacing_before, "touch");
        assert_eq!(
            first
                .depth_info
                .positions
                .iter()
                .map(|p| p.ty)
                .collect::<Vec<_>>(),
            vec![PositionType::Solo, PositionType::Start]
        );
        assert_eq!(
            first
                .depth_info
                .positions
                .iter()
                .map(|p| (p.idx, p.len))
                .collect::<Vec<_>>(),
            vec![(1, 3), (0, 3)]
        );

        let last = match &sequence.elements[3] {
            ReflowElement::Block(block) => block,
            ReflowElement::Point(_) => panic!("expected trailing identifier block"),
        };
        assert_eq!(arena.raw(last.segment), "foo");
        assert_eq!(last.config.spacing_after, "touch:inline");
        assert_eq!(
            last.depth_info
                .positions
                .iter()
                .map(|p| p.ty)
                .collect::<Vec<_>>(),
            vec![PositionType::Solo, PositionType::End]
        );
        assert_eq!(
            last.depth_info
                .positions
                .iter()
                .map(|p| (p.idx, p.len))
                .collect::<Vec<_>>(),
            vec![(1, 3), (2, 3)]
        );
    }
}

// LT01 respace
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub(crate) enum FixKind {
    Delete,
    Replace,
    CreateAfter,
    CreateBefore,
}

impl FixKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FixKind::Delete => "delete",
            FixKind::Replace => "replace",
            FixKind::CreateAfter => "create_after",
            FixKind::CreateBefore => "create_before",
        }
    }
}

/// One `LintResult` with its single `LintFix`. `edit` is the replacement
/// whitespace for `Replace`; creations always insert one space.
pub(crate) struct RespaceResult {
    pub anchor: NodeId,
    pub description: String,
    pub kind: FixKind,
    pub fix_anchor: NodeId,
    pub edit: String,
}

/// Python's `repr()` of a str.
fn py_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c if !c.is_ascii() && (c.is_whitespace() || c.is_control()) => {
                let n = c as u32;
                if n <= 0xff {
                    out.push_str(&format!("\\x{n:02x}"));
                } else if n <= 0xffff {
                    out.push_str(&format!("\\u{n:04x}"));
                } else {
                    out.push_str(&format!("\\U{n:08x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// `helpers.pretty_segment_name`.
fn pretty_segment_name(arena: &Arena, seg: NodeId) -> String {
    if arena.is_type(seg, "symbol") {
        format!(
            "{} {}",
            arena.get_type(seg).replace('_', " "),
            py_repr(&arena.raw(seg))
        )
    } else if arena.is_type(seg, "keyword") {
        format!("{} keyword", py_repr(&arena.raw(seg)))
    } else {
        arena.get_type(seg).replace('_', " ")
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_literal(arena: &Arena, seg: NodeId) -> bool {
    arena.pos_marker(seg).is_none_or(|pm| pm.is_literal())
}

const OPERATOR_CHARS: &str = "+-*/<>=~!@#%^&|`?";

fn would_join_words(arena: &Arena, prev: &ReflowBlock, next: &ReflowBlock) -> bool {
    let (p, n) = (arena.raw(prev.segment), arena.raw(next.segment));
    matches!((p.chars().last(), n.chars().next()), (Some(a), Some(b)) if is_word_char(a) && is_word_char(b))
}

fn would_fuse_tokens(arena: &Arena, prev: Option<&ReflowBlock>, next: Option<&ReflowBlock>) -> bool {
    let (Some(prev), Some(next)) = (prev, next) else {
        return false;
    };
    let (p, n) = (arena.raw(prev.segment), arena.raw(next.segment));
    let (Some(a), Some(b)) = (p.chars().last(), n.chars().next()) else {
        return false;
    };
    if a == '-' && b == '-' {
        return true;
    }
    (arena.is_type(prev.segment, "sign_indicator") || arena.is_type(prev.segment, "tilde"))
        && OPERATOR_CHARS.contains(b)
}

/// `_unpack_constraint`. `None` for a modifier Python would reject.
fn unpack_constraint<'a>(constraint: &'a str, strip_newlines: &mut bool) -> Option<&'a str> {
    if constraint == "inline" {
        *strip_newlines = true;
        return Some("touch");
    }
    if constraint.starts_with("align") {
        return Some(constraint);
    }
    let (head, modifier) = constraint.split_once(':').unwrap_or((constraint, ""));
    match modifier {
        "" => {}
        "inline" => *strip_newlines = true,
        _ => return None,
    }
    Some(head)
}

fn head(constraint: &str) -> &str {
    constraint.split(':').next().unwrap_or("")
}

/// `determine_constraints`: (pre, post, strip_newlines).
fn determine_constraints<'a>(
    arena: &Arena,
    prev: Option<&'a ReflowBlock>,
    next: Option<&'a ReflowBlock>,
    strip_newlines: bool,
) -> Option<(&'a str, &'a str, bool)> {
    let mut strip = strip_newlines;
    let mut pre = unpack_constraint(
        prev.map_or("single", |b| b.config.spacing_after.as_str()),
        &mut strip,
    )?;
    let mut post = unpack_constraint(
        next.map_or("single", |b| b.config.spacing_before.as_str()),
        &mut strip,
    )?;

    let mut within_spacing = "";
    if let (Some(p), Some(n)) = (prev, next) {
        let (a, b) = (&p.depth_info.stack, &n.depth_info.stack);
        let common = a.iter().zip(b.iter()).take_while(|(x, y)| x == y).count();
        let mut within = p
            .stack_spacing_configs
            .iter()
            .find(|(i, _)| *i as usize + 1 == common)
            .map(|(_, c)| c.as_str());
        if head(within.unwrap_or("")) != "any" {
            for (i, c) in p.stack_spacing_configs.iter().rev() {
                if head(c) == "any" && (*i as usize) < common {
                    within = Some(c.as_str());
                    break;
                }
            }
        }
        if let Some(w) = within {
            within_spacing = unpack_constraint(w, &mut strip)?;
        }
        if arena.is_type(p.segment, "comment") || arena.is_type(n.segment, "comment") {
            strip = false;
        }
    }

    match within_spacing {
        "touch" => {
            if pre != "any" {
                pre = "touch";
            }
            if post != "any" {
                post = "touch";
            }
        }
        "any" => {
            pre = "any";
            post = "any";
        }
        "single" | "" => {}
        _ => return None,
    }

    if pre == "touch" || post == "touch" {
        if let (Some(p), Some(n)) = (prev, next) {
            if would_join_words(arena, p, n) {
                if pre == "touch" {
                    pre = "single";
                }
                if post == "touch" {
                    post = "single";
                }
            }
        }
    }

    if strip
        && (matches!(pre, "touch" | "any") || matches!(post, "touch" | "any"))
        && would_fuse_tokens(arena, prev, next)
    {
        strip = false;
    }
    Some((pre, post, strip))
}

type Location = (usize, usize);
type VisualColumns = HashMap<(*const (), bool), Vec<usize>>;

fn alignment_loc(arena: &Arena, id: NodeId, source: bool) -> Option<Location> {
    let pm = arena.pos_marker(id)?;
    Some(if source {
        pm.source_position()
    } else {
        pm.working_loc()
    })
}

fn alignment_visual_column(
    arena: &Arena,
    id: NodeId,
    source: bool,
    tab: usize,
    end: bool,
    visual_columns: &mut VisualColumns,
) -> Option<usize> {
    let pm = arena.pos_marker(id)?;
    let file = &pm.templated_file;
    let (text, slice) = if source {
        (&file.source_str, &pm.source_slice)
    } else {
        (&file.templated_str, &pm.templated_slice)
    };
    let columns = visual_columns
        .entry((Arc::as_ptr(file).cast(), source))
        .or_insert_with(|| {
            let mut columns = Vec::with_capacity(text.len() + 1);
            let mut col = 0;
            columns.push(col);
            for c in text.chars() {
                col = match c {
                    '\n' => 0,
                    '\t' => (col / tab + 1) * tab,
                    _ => col + 1,
                };
                columns.push(col);
            }
            columns
        });
    let offset = if end { slice.stop } else { slice.start };
    columns.get(offset).or_else(|| columns.last()).copied()
}

fn alignment_col(
    arena: &Arena,
    id: NodeId,
    source: bool,
    tab: Option<usize>,
    visual_columns: &mut VisualColumns,
) -> Option<usize> {
    Some(match tab {
        Some(tab) => alignment_visual_column(arena, id, source, tab, false, visual_columns)?,
        None => alignment_loc(arena, id, source)?.1,
    })
}

fn alignment_end(arena: &Arena, id: NodeId, source: bool) -> Option<Location> {
    let pm = arena.pos_marker(id)?;
    Some(if source {
        pm.templated_file
            .get_line_pos_of_char_pos(pm.source_slice.stop, true)
    } else {
        pm.working_loc_after(&arena.raw(id))
    })
}

struct AlignmentGroup {
    positions: HashMap<Location, usize>,
    counts: Vec<usize>,
    maxima: Vec<Option<usize>>,
    // Prefix maxima preserve the original first-raw-at-or-after lookup even
    // when source positions are not monotonic (e.g. template loops).
    raw_prefix: Vec<Location>,
    code_by_line: HashMap<usize, Vec<(usize, NodeId)>>,
}

impl AlignmentGroup {
    fn new(
        arena: &Arena,
        siblings: &[NodeId],
        raws: &[NodeId],
        source: bool,
        tab: Option<usize>,
        visual_columns: &mut VisualColumns,
    ) -> Option<Self> {
        let mut by_line: HashMap<usize, Vec<(usize, NodeId)>> = HashMap::new();
        for &sibling in siblings {
            let line = alignment_loc(arena, sibling, source)?.0;
            let col = alignment_col(arena, sibling, source, tab, visual_columns)?;
            by_line.entry(line).or_default().push((col, sibling));
        }

        let mut positions = HashMap::new();
        let mut counts = Vec::new();
        let mut by_working: HashMap<Location, Vec<(usize, usize)>> = HashMap::new();
        for (line, segs) in &mut by_line {
            segs.sort_by_key(|(col, _)| *col);
            for (index, &(col, sibling)) in segs.iter().enumerate() {
                positions.entry((*line, col)).or_insert(index);
                if counts.len() <= index {
                    counts.resize(index + 1, 0);
                }
                counts[index] += 1;
                by_working
                    .entry(arena.pos_marker(sibling)?.working_loc())
                    .or_default()
                    .push((index, *line));
            }
        }

        let mut maxima = vec![Some(0usize); counts.len()];
        let mut raw_prefix = Vec::new();
        let mut code_by_line: HashMap<usize, Vec<(usize, NodeId)>> = HashMap::new();
        let mut last_code = None;
        for &raw in raws {
            if let Some(pm) = arena.pos_marker(raw) {
                if let Some(code) = last_code {
                    for &(index, line) in by_working.get(&pm.working_loc()).into_iter().flatten() {
                        if counts[index] <= 1 || maxima[index].is_none() {
                            continue;
                        }
                        maxima[index] = (|| {
                            let end = alignment_end(arena, code, source)?;
                            let previous = maxima[index]?;
                            if end.0 != line {
                                return Some(previous);
                            }
                            let col = match tab {
                                Some(tab) => alignment_visual_column(
                                    arena,
                                    code,
                                    source,
                                    tab,
                                    true,
                                    visual_columns,
                                )?,
                                None => end.1,
                            };
                            Some(previous.max(col))
                        })();
                    }
                }
                let loc = alignment_loc(arena, raw, source)?;
                let prefix = raw_prefix
                    .last()
                    .copied()
                    .map_or(loc, |p: Location| p.max(loc));
                let index = raw_prefix.len();
                raw_prefix.push(prefix);
                if arena.is_code(raw) {
                    code_by_line.entry(loc.0).or_default().push((index, raw));
                }
            }
            if arena.is_code(raw) {
                last_code = Some(raw);
            }
        }
        Some(Self {
            positions,
            counts,
            maxima,
            raw_prefix,
            code_by_line,
        })
    }

    fn spacing(
        &self,
        arena: &Arena,
        ws: NodeId,
        next: NodeId,
        source: bool,
        tab: Option<usize>,
        visual_columns: &mut VisualColumns,
    ) -> Option<String> {
        let next_loc = (
            alignment_loc(arena, next, source)?.0,
            alignment_col(arena, next, source, tab, visual_columns)?,
        );
        let Some(&index) = self.positions.get(&next_loc) else {
            return Some(" ".to_string());
        };
        if self.counts[index] <= 1 {
            return Some(" ".to_string());
        }
        let max_pos = self.maxima[index]?;
        let ws_loc = alignment_loc(arena, ws, source)?;
        let limit = self.raw_prefix.partition_point(|loc| *loc < ws_loc);
        let code_before = self.code_by_line.get(&ws_loc.0).and_then(|codes| {
            let end = codes.partition_point(|(idx, _)| *idx < limit);
            end.checked_sub(1).map(|i| codes[i].1)
        });
        let current = match (code_before, tab) {
            (Some(code), Some(tab)) => {
                alignment_visual_column(arena, code, source, tab, true, visual_columns)?
            }
            (Some(code), None) => alignment_end(arena, code, source)?.1,
            (None, _) => alignment_col(arena, ws, source, tab, visual_columns)?,
        };
        if let Some(tab) = tab {
            let target = (max_pos / tab + 1) * tab;
            let (mut at, mut tabs) = (current, 0);
            while at < target {
                at = (at / tab + 1) * tab;
                tabs += 1;
            }
            return Some("\t".repeat(tabs));
        }
        let pad = (1 + max_pos as i64 - current as i64).max(1);
        Some(" ".repeat(pad as usize))
    }
}

struct AlignmentContext {
    siblings: Vec<NodeId>,
    raws: Vec<NodeId>,
    has_templated: bool,
    source: Option<Option<AlignmentGroup>>,
    templated: Option<Option<AlignmentGroup>>,
}

impl AlignmentContext {
    fn new(arena: &Arena, parent: NodeId, seg_type: &str, scope: Option<&str>) -> Self {
        let mut siblings = Vec::new();
        let mut stack = vec![(parent, false)];
        while let Some((id, blocked)) = stack.pop() {
            if arena.is_type(id, seg_type) && !blocked {
                siblings.push(id);
            }
            if !arena.descendant_type_set(id).contains(seg_type) {
                continue;
            }
            let child_blocked = blocked || scope.is_some_and(|sc| arena.is_type(id, sc));
            stack.extend(arena.children(id).iter().rev().map(|c| (*c, child_blocked)));
        }
        let raws = arena.raw_segments(parent);
        let has_templated = siblings.iter().any(|s| !is_literal(arena, *s))
            || raws
                .iter()
                .any(|r| arena.is_code(*r) && !is_literal(arena, *r));
        Self {
            siblings,
            raws,
            has_templated,
            source: None,
            templated: None,
        }
    }
}

#[derive(Default)]
struct AlignmentCache {
    contexts: HashMap<NodeId, HashMap<String, AlignmentContext>>,
    visual_columns: VisualColumns,
}

/// `_determine_aligned_inline_spacing`, sharing group work within one respace.
fn aligned_spacing(
    arena: &Arena,
    ws: NodeId,
    next: NodeId,
    constraint: &str,
    tab: Option<usize>,
    cache: &mut AlignmentCache,
) -> Option<String> {
    let mut parts = constraint.split(':').skip(1);
    let seg_type = parts.next()?;
    let (within, scope, space) = (parts.next(), parts.next(), parts.next());

    let mut parent = None;
    let mut up = arena.parent(next);
    while let Some(id) = up {
        if within.is_some_and(|w| arena.is_type(id, w)) {
            parent = Some(id);
        }
        if scope.is_some_and(|sc| arena.is_type(id, sc)) {
            break;
        }
        up = arena.parent(id);
    }
    let Some(parent) = parent else {
        return Some(" ".to_string());
    };
    let next_pos = arena.pos_marker(next)?;
    let contexts = cache.contexts.entry(parent).or_default();
    if !contexts.contains_key(constraint) {
        contexts.insert(
            constraint.to_string(),
            AlignmentContext::new(arena, parent, seg_type, scope),
        );
    }
    let context = contexts.get_mut(constraint)?;
    let source = match space {
        Some("source") => true,
        Some("templated") => false,
        _ => context.has_templated || !next_pos.is_literal(),
    };
    let group = if source {
        &mut context.source
    } else {
        &mut context.templated
    };
    group
        .get_or_insert_with(|| {
            AlignmentGroup::new(
                arena,
                &context.siblings,
                &context.raws,
                source,
                tab,
                &mut cache.visual_columns,
            )
        })
        .as_ref()?
        .spacing(arena, ws, next, source, tab, &mut cache.visual_columns)
}

fn delete(seg: NodeId, description: &str) -> RespaceResult {
    RespaceResult {
        anchor: seg,
        description: description.to_string(),
        kind: FixKind::Delete,
        fix_anchor: seg,
        edit: String::new(),
    }
}

/// `ReflowReflowPoint.respace_point` for one point. `None` = leave it to Python.
fn respace_point(
    arena: &Arena,
    point: &ReflowPoint,
    prev: Option<&ReflowBlock>,
    next: Option<&ReflowBlock>,
    tab: Option<usize>,
    alignment_cache: &mut AlignmentCache,
    results: &mut Vec<RespaceResult>,
) -> Option<()> {
    let (pre, post, strip) = determine_constraints(arena, prev, next, false)?;

    // `process_spacing`.
    let mut removed: Vec<NodeId> = Vec::new();
    let mut last_ws: Vec<NodeId> = Vec::new();
    for &seg in &point.segments {
        if arena.is_type(seg, "whitespace") {
            last_ws.push(seg);
        } else if arena.is_type(seg, "newline") || arena.is_type(seg, "end_of_file") {
            if arena.pos_marker(seg).is_some_and(|pm| !pm.is_literal()) {
                last_ws.clear();
                continue;
            }
            if strip && arena.is_type(seg, "newline") {
                removed.push(seg);
                results.push(delete(seg, "Unexpected line break."));
                continue;
            }
            for &ws in &last_ws {
                removed.push(ws);
                results.push(delete(ws, "Unnecessary trailing whitespace."));
            }
            last_ws.clear();
        }
    }
    for &ws in last_ws.iter().skip(1) {
        removed.push(ws);
        results.push(delete(ws, "Removing duplicate whitespace."));
    }
    let mut last_whitespace = last_ws.first().copied();
    let next_is_eof = next.is_some_and(|b| arena.is_type(b.segment, "end_of_file"));

    if next_is_eof {
        if let Some(ws) = last_whitespace.take() {
            results.push(delete(
                ws,
                "Unnecessary trailing whitespace at end of file.",
            ));
            removed.push(ws);
        }
    }

    let has_newline = point
        .segments
        .iter()
        .any(|s| !removed.contains(s) && arena.is_type(*s, "newline"));
    if (has_newline && !strip) || next_is_eof {
        // Indentation's job, bar one case: whitespace after a newline where
        // the positions imply something was removed between them. That needs
        // the earlier result it belongs to, so hand the file back.
        if let Some(ws) = last_whitespace {
            let ws_idx = point.segments.iter().position(|s| *s == ws)?;
            if ws_idx > 0 {
                let mut prev_seg = point.segments[ws_idx - 1];
                for i in (0..ws_idx).rev() {
                    prev_seg = point.segments[i];
                    if !arena.is_type(prev_seg, "indent") {
                        break;
                    }
                }
                if arena.is_type(prev_seg, "newline") {
                    let end = arena
                        .pos_marker(prev_seg)?
                        .working_loc_after(&arena.raw(prev_seg));
                    let start = arena.pos_marker(ws)?.working_loc();
                    if end < start {
                        return None;
                    }
                }
            }
        }
        return Some(());
    }

    if let Some(ws) = last_whitespace {
        // `handle_respace__inline_with_space`.
        if pre == "any" || post == "any" {
            return Some(());
        }
        if pre == "touch" || post == "touch" {
            if would_fuse_tokens(arena, prev, next) {
                return Some(());
            }
            let description = match next {
                Some(n) => format!(
                    "Unexpected whitespace before {}.",
                    pretty_segment_name(arena, n.segment)
                ),
                None => "Unexpected whitespace".to_string(),
            };
            results.push(delete(ws, &description));
            return Some(());
        }
        let raw = arena.raw(ws);
        if let (true, Some(n)) = (post.starts_with("align"), next) {
            let desired = aligned_spacing(arena, ws, n.segment, post, tab, alignment_cache)?;
            if raw != desired {
                let seg_type = post.split(':').nth(1).unwrap_or("");
                results.push(RespaceResult {
                    anchor: ws,
                    description: format!(
                        "{} elements are expected to be aligned. Found incorrect whitespace before {}: {}.",
                        py_repr(seg_type),
                        pretty_segment_name(arena, n.segment),
                        py_repr(&raw)
                    ),
                    kind: FixKind::Replace,
                    fix_anchor: ws,
                    edit: desired,
                });
            }
            return Some(());
        }
        if pre != "single" || post != "single" {
            return None;
        }
        if raw != " " {
            let description = match next {
                Some(n) => format!(
                    "Expected only single space before {}. Found {}.",
                    pretty_segment_name(arena, n.segment),
                    py_repr(&raw)
                ),
                None => format!("Expected only single space. Found {}.", py_repr(&raw)),
            };
            results.push(RespaceResult {
                anchor: ws,
                description,
                kind: FixKind::Replace,
                fix_anchor: ws,
                edit: " ".to_string(),
            });
        }
        return Some(());
    }

    // `handle_respace__inline_without_space`.
    if matches!(pre, "touch" | "any") || matches!(post, "touch" | "any") {
        return Some(());
    }
    // An aligned element with no space yet gets one: a later pass aligns it.
    if !post.starts_with("align") && (pre != "single" || post != "single") {
        return None;
    }
    // A neighbour with no position is itself an insertion; Python folds the
    // new whitespace into that insertion's fix.
    if prev.is_some_and(|b| arena.pos_marker(b.segment).is_none())
        || next.is_some_and(|b| arena.pos_marker(b.segment).is_none())
    {
        return None;
    }
    let description = match (prev, next) {
        (Some(p), Some(n)) => format!(
            "Expected single whitespace between {} and {}.",
            pretty_segment_name(arena, p.segment),
            pretty_segment_name(arena, n.segment)
        ),
        _ => "Expected single whitespace.".to_string(),
    };
    match (prev, next) {
        (Some(p), n) => results.push(RespaceResult {
            anchor: n.map_or(p.segment, |n| n.segment),
            description,
            kind: FixKind::CreateAfter,
            fix_anchor: p.segment,
            edit: " ".to_string(),
        }),
        (None, Some(n)) => results.push(RespaceResult {
            anchor: n.segment,
            description,
            kind: FixKind::CreateBefore,
            fix_anchor: n.segment,
            edit: " ".to_string(),
        }),
        (None, None) => {}
    }
    Some(())
}

/// `ReflowSequence.respace()`. `None` = a case this doesn't cover.
pub(crate) fn respace(
    arena: &Arena,
    seq: &ReflowSequence,
    indent_unit: &str,
    tab_space_size: usize,
) -> Option<Vec<RespaceResult>> {
    // The tab size, when indenting (and so aligning) with tabs.
    let tab = (indent_unit == "tab" && tab_space_size > 0).then_some(tab_space_size);
    let mut results = Vec::new();
    let mut alignment_cache = AlignmentCache::default();
    let block = |i: usize| match seq.elements.get(i) {
        Some(ReflowElement::Block(b)) => Some(&**b),
        _ => None,
    };
    for (idx, elem) in seq.elements.iter().enumerate() {
        if let ReflowElement::Point(point) = elem {
            let prev = if idx > 0 { block(idx - 1) } else { None };
            respace_point(
                arena,
                point,
                prev,
                block(idx + 1),
                tab,
                &mut alignment_cache,
                &mut results,
            )?;
        }
    }
    Some(results)
}
