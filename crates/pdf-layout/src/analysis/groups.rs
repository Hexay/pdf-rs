//! group_textboxes, LTTextGroup.analyze and IndexAssigner.
use super::boxes::TextBox;
use super::field::Field;
use super::pairs::PairQueue;
use super::{EMPTY_BBOX, expand};
use crate::items::GroupNode;
use pdf_core::error::{PdfError, Result};
use pdf_core::num::Rect;

struct Group {
    vertical: bool,
    bbox: Rect,
    children: [u32; 2],
    /// Levels of groups, this one included.
    depth: u32,
}

/// Text boxes followed by the groups in creation order; indexed by seq.
struct Tree<'a> {
    boxes: &'a [TextBox],
    groups: Vec<Group>,
}

impl Tree<'_> {
    fn group(&self, seq: u32) -> Option<&Group> {
        (seq as usize).checked_sub(self.boxes.len()).map(|g| &self.groups[g])
    }

    /// (vertical, bbox, depth)
    fn node(&self, seq: u32) -> (bool, &Rect, u32) {
        match self.group(seq) {
            Some(g) => (g.vertical, &g.bbox, g.depth),
            None => {
                let b = &self.boxes[seq as usize];
                (b.vertical, &b.bbox, 0)
            }
        }
    }

    fn rect(&self, seq: u32) -> [f64; 4] {
        self.node(seq).1.map(|n| n.v)
    }

    fn merge(&mut self, obj1: u32, obj2: u32) -> u32 {
        let (a, b) = (self.node(obj1), self.node(obj2));
        let mut bbox = EMPTY_BBOX;
        expand(&mut bbox, a.1);
        expand(&mut bbox, b.1);
        let group = Group {
            vertical: a.0 || b.0,
            bbox,
            children: [obj1, obj2],
            depth: a.2.max(b.2) + 1,
        };
        self.groups.push(group);
        (self.boxes.len() + self.groups.len() - 1) as u32
    }

    /// The group's children after LTTextGroup.analyze.
    fn sorted_children(&self, group: &Group, boxes_flow: f64) -> [u32; 2] {
        let key = |seq: u32| {
            let [x0, y0, x1, y1] = self.rect(seq);
            if group.vertical {
                -(1.0 + boxes_flow) * (x0 + x1) - (1.0 - boxes_flow) * y1
            } else {
                (1.0 - boxes_flow) * x0 - (1.0 + boxes_flow) * (y0 + y1)
            }
        };
        let [first, second] = group.children;
        if key(second) < key(first) { [second, first] } else { [first, second] }
    }

    /// Analyzes and indexes the subtree; `order` lists the boxes by assigned index.
    fn finish(&self, seq: u32, boxes_flow: f64, order: &mut Vec<u32>) -> GroupNode {
        let Some(group) = self.group(seq) else {
            order.push(seq);
            return GroupNode::Box(order.len() as i64 - 1);
        };
        let children = self
            .sorted_children(group, boxes_flow)
            .map(|child| self.finish(child, boxes_flow, order))
            .into();
        GroupNode::Group { vertical: group.vertical, bbox: group.bbox, children }
    }

    /// `finish` without the nodes.
    fn index_boxes(&self, seq: u32, boxes_flow: f64, order: &mut Vec<u32>) {
        match self.group(seq) {
            None => order.push(seq),
            Some(group) => {
                for child in self.sorted_children(group, boxes_flow) {
                    self.index_boxes(child, boxes_flow, order);
                }
            }
        }
    }
}

pub(super) struct Grouped {
    /// Empty unless asked for.
    pub groups: Vec<GroupNode>,
    /// Positions in `boxes`, by assigned index.
    pub order: Vec<u32>,
}

/// `max_depth` bounds the nesting of groups.
pub(super) fn group_textboxes(
    boxes: &[TextBox],
    plane: [f64; 4],
    boxes_flow: f64,
    max_depth: u32,
    want_groups: bool,
) -> Result<Grouped> {
    let n = boxes.len() as u32;
    let mut tree = Tree { boxes, groups: Vec::with_capacity(boxes.len()) };
    let mut field = Field::new(plane, boxes.len());
    // Lines name boxes, so ids above every box id are free for groups.
    let first_group_id = boxes.iter().map(|b| b.id + 1).max().unwrap_or(0);
    let id_of = |seq: u32| match boxes.get(seq as usize) {
        Some(b) => b.id,
        None => first_group_id + (seq - n),
    };
    for seq in 0..n {
        field.push(id_of(seq), &tree.rect(seq));
    }

    // The original reuses one heap, where pairs found blocked are requeued behind all others.
    // `fresh` holds the untested pairs; once it is empty, every live pair is a blocked one, so
    // `blocked` can simply enumerate all of them.
    let mut fresh = PairQueue::default();
    let mut blocked = PairQueue::default();
    let mut blocked_rows = 0;
    for seq in 0..n {
        fresh.push_row(&field, seq, id_of(seq), tree.rect(seq));
    }
    for _ in 1..n {
        let pair = loop {
            let Some(pair) = fresh.pop(&field) else {
                for seq in blocked_rows..field.next_seq() {
                    if field.is_alive(seq) {
                        blocked.push_row(&field, seq, id_of(seq), tree.rect(seq));
                    }
                }
                blocked_rows = field.next_seq();
                break blocked.pop(&field);
            };
            let (a, b) = (pair.obj1, pair.obj2);
            let owner = tree.rect(a);
            let Some(blocker) = field.blocker((a, &owner), (b, &tree.rect(b))) else {
                break Some(pair);
            };
            fresh.skip_blocked(&field, pair, field.shield(blocker, &owner));
        };
        let Some(pair) = pair else { break };
        let group = tree.merge(pair.obj1, pair.obj2);
        if tree.node(group).2 > max_depth {
            return Err(PdfError::Unsupported("text groups nested too deeply"));
        }
        field.remove(pair.obj1);
        field.remove(pair.obj2);
        let rect = tree.rect(group);
        field.push(id_of(group), &rect);
        fresh.push_row(&field, group, id_of(group), rect);
    }

    let mut order = Vec::with_capacity(boxes.len());
    let mut groups = Vec::new();
    for seq in field.alive_seqs() {
        if want_groups {
            groups.push(tree.finish(seq, boxes_flow, &mut order));
        } else {
            tree.index_boxes(seq, boxes_flow, &mut order);
        }
    }
    Ok(Grouped { groups, order })
}
