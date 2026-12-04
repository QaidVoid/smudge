//! An ordered paragraph index with cached text and layout measurements.

use std::ops::{Add, Index, Range};

/// Measurements of one paragraph or an aggregate over several paragraphs.
#[derive(Copy, Clone, Default)]
pub(super) struct Metrics {
    /// Number of bytes, including paragraph separators.
    pub bytes: usize,
    /// Total logical height.
    pub height: f64,
    /// Maximum layout width.
    pub width: f32,
    /// Maximum layout width including trailing space.
    pub full_width: f32,
    /// Number of paragraphs without a layout.
    pub missing: usize,
}

impl Metrics {
    const IDENTITY: Self = Self {
        bytes: 0,
        height: 0.0,
        width: f32::NEG_INFINITY,
        full_width: f32::NEG_INFINITY,
        missing: 0,
    };

    fn combine(self, other: Self) -> Self {
        Self {
            bytes: self.bytes + other.bytes,
            height: self.height + other.height,
            width: self.width.max(other.width),
            full_width: self.full_width.max(other.full_width),
            missing: self.missing + other.missing,
        }
    }
}

/// An AVL sequence indexed by paragraph rank, byte offset, or vertical offset.
pub(super) struct ParagraphIndex<T> {
    root: Link<T>,
}

type Link<T> = Option<Box<Node<T>>>;

struct Node<T> {
    value: T,
    own: Metrics,
    left: Link<T>,
    right: Link<T>,
    total: Metrics,
    len: usize,
    height: usize,
}

impl<T> Default for ParagraphIndex<T> {
    fn default() -> Self {
        Self { root: None }
    }
}

impl<T> ParagraphIndex<T> {
    /// Returns the number of paragraphs.
    pub(super) fn len(&self) -> usize {
        Node::len(&self.root)
    }

    /// Returns aggregate measurements of the entire sequence.
    pub(super) fn total(&self) -> Metrics {
        self.root
            .as_ref()
            .map_or_else(Metrics::default, |n| n.total)
    }

    /// Returns aggregate measurements of the paragraphs before `index`.
    pub(super) fn prefix(&self, mut index: usize) -> Metrics {
        assert!(index <= self.len());
        if index == 0 {
            return Metrics::default();
        }
        if index == self.len() {
            return self.total();
        }

        let mut result = Metrics::IDENTITY;
        let mut subtree = self.root.as_deref();
        while let Some(node) = subtree {
            let left_len = Node::len(&node.left);
            if index < left_len {
                subtree = node.left.as_deref();
            } else {
                result = result.combine(Node::metrics(&node.left));
                if index == left_len {
                    break;
                }
                result = result.combine(node.own);
                index -= left_len + 1;
                if index == 0 {
                    break;
                }
                subtree = node.right.as_deref();
            }
        }
        result
    }

    /// Returns the paragraph covering `byte`, clamped to the last paragraph.
    /// An exact boundary belongs to the following paragraph.
    pub(super) fn at_byte(&self, byte: usize) -> usize {
        self.locate(|m| m.bytes, |boundary| byte < boundary)
    }

    /// Returns the paragraph covering `y`, clamped to the first or last one.
    /// An exact boundary belongs to the following paragraph.
    pub(super) fn at_y(&self, y: f32) -> usize {
        if y < 0.0 {
            return 0;
        }
        self.locate(|m| m.height, |boundary| y < boundary as f32)
    }

    fn locate<M: Copy + Default + Add<Output = M>>(
        &self,
        measure: impl Fn(Metrics) -> M,
        before: impl Fn(M) -> bool,
    ) -> usize {
        let mut subtree = self.root.as_deref();
        let mut rank = 0;
        let mut found = 0;
        let mut offset = M::default();
        while let Some(node) = subtree {
            let start = offset + measure(Node::metrics(&node.left));
            if before(start) {
                subtree = node.left.as_deref();
            } else {
                found = rank + Node::len(&node.left);
                rank = found + 1;
                offset = start + measure(node.own);
                subtree = node.right.as_deref();
            }
        }
        found
    }

    /// Replaces the paragraphs in `range` with the provided entries.
    pub(super) fn splice(
        &mut self,
        range: Range<usize>,
        mut entries: impl ExactSizeIterator<Item = (T, Metrics)>,
    ) {
        assert!(range.start <= range.end && range.end <= self.len());
        let inserted = Node::build(entries.len(), &mut entries);
        let (left, tail) = Node::split(self.root.take(), range.start);
        let (removed, right) = Node::split(tail, range.end - range.start);
        self.root = Node::join(Node::join(left, inserted), right);
        drop(removed);
    }

    /// Updates a paragraph and replaces its measurements with the result.
    pub(super) fn update(&mut self, index: usize, f: impl FnOnce(&mut T) -> Metrics) {
        assert!(index < self.len());
        self.root
            .as_mut()
            .expect("an in-bounds rank has a root")
            .update(index, f);
    }

    /// Updates every paragraph and recomputes all aggregate measurements.
    pub(super) fn update_all(&mut self, mut f: impl FnMut(&mut T) -> Metrics) {
        if let Some(root) = &mut self.root {
            root.update_all(&mut f);
        }
    }

    /// Returns the rank of the first paragraph with a missing layout.
    pub(super) fn first_missing(&self) -> Option<usize> {
        let mut subtree = self.root.as_deref();
        let mut rank = 0;
        while let Some(node) = subtree {
            if node.total.missing == 0 {
                return None;
            }
            if Node::metrics(&node.left).missing > 0 {
                subtree = node.left.as_deref();
            } else {
                rank += Node::len(&node.left);
                if node.own.missing > 0 {
                    return Some(rank);
                }
                rank += 1;
                subtree = node.right.as_deref();
            }
        }
        None
    }

    /// Iterates forward from `index`, seeking each item by rank in
    /// logarithmic time so the walk needs no stack.
    pub(super) fn iter_from(&self, index: usize) -> impl Iterator<Item = &T> {
        (index.min(self.len())..self.len()).map(move |rank| &self[rank])
    }
}

impl<T> Index<usize> for ParagraphIndex<T> {
    type Output = T;

    fn index(&self, mut index: usize) -> &Self::Output {
        let mut subtree = self.root.as_deref();
        while let Some(node) = subtree {
            let left_len = Node::len(&node.left);
            match index.cmp(&left_len) {
                std::cmp::Ordering::Less => subtree = node.left.as_deref(),
                std::cmp::Ordering::Equal => return &node.value,
                std::cmp::Ordering::Greater => {
                    index -= left_len + 1;
                    subtree = node.right.as_deref();
                }
            }
        }
        panic!("paragraph index out of bounds");
    }
}

impl<T> Node<T> {
    fn len(link: &Link<T>) -> usize {
        link.as_ref().map_or(0, |n| n.len)
    }

    fn height(link: &Link<T>) -> usize {
        link.as_ref().map_or(0, |n| n.height)
    }

    fn metrics(link: &Link<T>) -> Metrics {
        link.as_ref().map_or(Metrics::IDENTITY, |n| n.total)
    }

    fn refresh(&mut self) {
        self.len = Self::len(&self.left) + 1 + Self::len(&self.right);
        self.height = 1 + Self::height(&self.left).max(Self::height(&self.right));
        self.total = Self::metrics(&self.left)
            .combine(self.own)
            .combine(Self::metrics(&self.right));
    }

    fn build(len: usize, entries: &mut impl Iterator<Item = (T, Metrics)>) -> Link<T> {
        if len == 0 {
            return None;
        }
        let left_len = len / 2;
        let left = Self::build(left_len, entries);
        let (value, own) = entries.next().expect("paragraph iterator ended early");
        let right = Self::build(len - left_len - 1, entries);
        let mut node = Self {
            value,
            own,
            left,
            right,
            total: own,
            len: 1,
            height: 1,
        };
        node.refresh();
        Some(Box::new(node))
    }

    fn split(tree: Link<T>, index: usize) -> (Link<T>, Link<T>) {
        if index == 0 {
            return (None, tree);
        }
        if index == Self::len(&tree) {
            return (tree, None);
        }
        let mut node = tree.expect("a split at an interior rank has a root");
        let left = node.left.take();
        let right = node.right.take();
        let left_len = Self::len(&left);
        if index <= left_len {
            let (head, rest) = Self::split(left, index);
            (head, Some(Self::join_with(rest, node, right)))
        } else {
            let (head, rest) = Self::split(right, index - left_len - 1);
            (Some(Self::join_with(left, node, head)), rest)
        }
    }

    fn join(left: Link<T>, right: Link<T>) -> Link<T> {
        match (left, right) {
            (None, right) => right,
            (left, None) => left,
            (Some(left), right) => {
                let (left, pivot) = Self::take_last(left);
                Some(Self::join_with(left, pivot, right))
            }
        }
    }

    fn take_last(mut node: Box<Self>) -> (Link<T>, Box<Self>) {
        if let Some(right) = node.right.take() {
            let (rest, last) = Self::take_last(right);
            node.right = rest;
            (Some(Self::balance(node)), last)
        } else {
            (node.left.take(), node)
        }
    }

    fn join_with(left: Link<T>, mut pivot: Box<Self>, right: Link<T>) -> Box<Self> {
        let left_height = Self::height(&left);
        let right_height = Self::height(&right);
        if left_height > right_height + 1 {
            let mut node = left.expect("the taller left subtree exists");
            node.right = Some(Self::join_with(node.right.take(), pivot, right));
            Self::balance(node)
        } else if right_height > left_height + 1 {
            let mut node = right.expect("the taller right subtree exists");
            node.left = Some(Self::join_with(left, pivot, node.left.take()));
            Self::balance(node)
        } else {
            pivot.left = left;
            pivot.right = right;
            pivot.refresh();
            pivot
        }
    }

    fn balance(mut node: Box<Self>) -> Box<Self> {
        let left_height = Self::height(&node.left);
        let right_height = Self::height(&node.right);
        if left_height > right_height + 1 {
            let left = node
                .left
                .as_ref()
                .expect("a left-heavy node has a left child");
            if Self::height(&left.right) > Self::height(&left.left) {
                node.left = node.left.take().map(Self::rotate_left);
            }
            Self::rotate_right(node)
        } else if right_height > left_height + 1 {
            let right = node
                .right
                .as_ref()
                .expect("a right-heavy node has a right child");
            if Self::height(&right.left) > Self::height(&right.right) {
                node.right = node.right.take().map(Self::rotate_right);
            }
            Self::rotate_left(node)
        } else {
            node.refresh();
            node
        }
    }

    fn rotate_left(mut node: Box<Self>) -> Box<Self> {
        let mut root = node
            .right
            .take()
            .expect("a left rotation has a right child");
        node.right = root.left.take();
        node.refresh();
        root.left = Some(node);
        root.refresh();
        root
    }

    fn rotate_right(mut node: Box<Self>) -> Box<Self> {
        let mut root = node.left.take().expect("a right rotation has a left child");
        node.left = root.right.take();
        node.refresh();
        root.right = Some(node);
        root.refresh();
        root
    }

    fn update(&mut self, index: usize, f: impl FnOnce(&mut T) -> Metrics) {
        let left_len = Self::len(&self.left);
        match index.cmp(&left_len) {
            std::cmp::Ordering::Less => self
                .left
                .as_mut()
                .expect("a smaller rank has a left subtree")
                .update(index, f),
            std::cmp::Ordering::Equal => self.own = f(&mut self.value),
            std::cmp::Ordering::Greater => self
                .right
                .as_mut()
                .expect("a greater rank has a right subtree")
                .update(index - left_len - 1, f),
        }
        self.refresh();
    }

    fn update_all(&mut self, f: &mut impl FnMut(&mut T) -> Metrics) {
        if let Some(left) = &mut self.left {
            left.update_all(f);
        }
        self.own = f(&mut self.value);
        if let Some(right) = &mut self.right {
            right.update_all(f);
        }
        self.refresh();
    }
}
