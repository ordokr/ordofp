//! # Persistent Ordered Set
//!
//! A persistent ordered set using a balanced binary search tree.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::borrow::Borrow;
use core::cmp::Ordering;
use core::fmt;
use core::iter::FromIterator;

// ============================================================================
// OrdSet
// ============================================================================

/// A persistent ordered set with O(log n) operations.
///
/// # Example
/// ```
/// use ordofp_core::pfds::OrdSet;
///
/// let set = OrdSet::new()
///     .insert(3)
///     .insert(1)
///     .insert(2);
///
/// assert!(set.contains(&2));
/// assert_eq!(set.len(), 3);
/// ```
pub struct OrdSet<A> {
    root: Option<Arc<Node<A>>>,
    len: usize,
}

struct Node<A> {
    value: A,
    left: Option<Arc<Self>>,
    right: Option<Arc<Self>>,
    height: u8,
}

impl<A: Clone> Clone for Node<A> {
    fn clone(&self) -> Self {
        Self {
            value: self.value.clone(),
            left: self.left.clone(),
            right: self.right.clone(),
            height: self.height,
        }
    }
}

impl<A> Node<A> {
    const fn new(value: A) -> Self {
        Self {
            value,
            left: None,
            right: None,
            height: 1,
        }
    }
}

fn height<A>(node: Option<&Arc<Node<A>>>) -> u8 {
    node.map_or(0, |n| n.height)
}

fn balance_factor<A>(node: &Node<A>) -> i8 {
    height(node.right.as_ref()).cast_signed() - height(node.left.as_ref()).cast_signed()
}

fn update_height<A>(node: &mut Node<A>) {
    node.height = 1 + core::cmp::max(height(node.left.as_ref()), height(node.right.as_ref()));
}

fn build_balanced_from_sorted_iter<A, I>(iter: &mut I, len: usize) -> (Option<Arc<Node<A>>>, u8)
where
    I: Iterator<Item = A>,
{
    if len == 0 {
        return (None, 0);
    }

    let left_len = len / 2;
    let right_len = len - left_len - 1;

    let (left, hl) = build_balanced_from_sorted_iter(iter, left_len);
    let value = iter.next().expect("iterator length mismatch");
    let (right, hr) = build_balanced_from_sorted_iter(iter, right_len);

    let height = 1 + core::cmp::max(hl, hr);

    (
        Some(Arc::new(Node {
            value,
            left,
            right,
            height,
        })),
        height,
    )
}

fn ordset_from_sorted_unique<A>(items: Vec<A>) -> OrdSet<A> {
    let len = items.len();
    let mut iter = items.into_iter();
    let (root, _) = build_balanced_from_sorted_iter(&mut iter, len);
    OrdSet { root, len }
}

/// A builder for [`OrdSet`] that collects items in any order and constructs a
/// balanced persistent ordered set upon [`finish`](OrdSetStructor::finish).
///
/// Use this when you need to insert many items before querying; it sorts and
/// deduplicates exactly once, which is more efficient than inserting into the
/// tree one element at a time.
pub struct OrdSetStructor<A> {
    items: Vec<A>,
}

impl<A> Default for OrdSetStructor<A> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<A> OrdSetStructor<A> {
    /// Creates an empty `OrdSetStructor` with no pre-allocated capacity.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self { items: Vec::new() }
    }

    /// Creates an empty `OrdSetStructor` with at least the given capacity pre-allocated.
    #[inline]
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            items: Vec::with_capacity(capacity),
        }
    }

    /// Stages a single element to be included in the final `OrdSet`.
    #[inline]
    pub fn push(&mut self, value: A) {
        self.items.push(value);
    }

    /// Stages all elements from an iterator to be included in the final `OrdSet`.
    #[inline]
    pub fn extend<I>(&mut self, iter: I)
    where
        I: IntoIterator<Item = A>,
    {
        self.items.extend(iter);
    }
}

impl<A: Ord> OrdSetStructor<A> {
    /// Sorts and deduplicates all staged elements, returning the final `OrdSet`.
    #[inline]
    #[must_use]
    pub fn finish(mut self) -> OrdSet<A> {
        self.items.sort();

        let mut unique: Vec<A> = Vec::with_capacity(self.items.len());
        for item in self.items {
            if let Some(last) = unique.last()
                && Ordering::Equal == last.cmp(&item)
            {
                continue;
            }
            unique.push(item);
        }

        ordset_from_sorted_unique(unique)
    }

    /// Finish building with parallel sort (requires `rayon` feature).
    ///
    /// Uses Rayon for parallel sorting when the entry count is large.
    #[cfg(feature = "rayon")]
    #[inline]
    #[must_use]
    pub fn finish_par(mut self) -> OrdSet<A>
    where
        A: Send,
    {
        use rayon::prelude::*;

        // Use parallel sort for large collections
        if self.items.len() > 1024 {
            self.items.par_sort();
        } else {
            self.items.sort();
        }

        let mut unique: Vec<A> = Vec::with_capacity(self.items.len());
        for item in self.items {
            if let Some(last) = unique.last()
                && Ordering::Equal == last.cmp(&item)
            {
                continue;
            }
            unique.push(item);
        }

        ordset_from_sorted_unique(unique)
    }
}

impl<A> Clone for OrdSet<A> {
    fn clone(&self) -> Self {
        Self {
            root: self.root.clone(),
            len: self.len,
        }
    }
}

impl<A: fmt::Debug> fmt::Debug for OrdSet<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.iter()).finish()
    }
}

impl<A> Default for OrdSet<A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<A: PartialEq> PartialEq for OrdSet<A> {
    fn eq(&self, other: &Self) -> bool {
        if self.len != other.len {
            return false;
        }
        self.iter().zip(other.iter()).all(|(a, b)| a == b)
    }
}

impl<A: Eq> Eq for OrdSet<A> {}

impl<A> OrdSet<A> {
    /// Create an empty set.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self { root: None, len: 0 }
    }

    /// Check if the set is empty.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Get the number of elements.
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns a builder ([`OrdSetStructor`]) for incrementally constructing an `OrdSet`.
    #[inline]
    #[must_use]
    pub const fn structor() -> OrdSetStructor<A> {
        OrdSetStructor::new()
    }
}

impl<A: Ord + Clone> OrdSet<A> {
    /// Insert an element.
    ///
    /// # Complexity
    /// O(log n)
    #[inline]
    #[must_use]
    pub fn insert(&self, value: A) -> Self {
        let (new_root, inserted) = insert_node(self.root.clone(), value);
        Self {
            root: Some(new_root),
            len: if inserted { self.len + 1 } else { self.len },
        }
    }

    /// Consuming insert that edits uniquely owned nodes in place and
    /// path-copies only nodes shared with a retained snapshot.
    ///
    /// # Complexity
    /// O(log n), with zero element clones when the set is uniquely owned.
    #[inline]
    #[must_use]
    pub fn insert_owned(mut self, value: A) -> Self {
        let (new_root, inserted) = insert_node(self.root.take(), value);
        Self {
            root: Some(new_root),
            len: if inserted { self.len + 1 } else { self.len },
        }
    }

    /// Remove an element.
    ///
    /// The probe may be any borrowed form of the element type (e.g. `&str` for
    /// `String`), avoiding an owned-value allocation for the probe.
    ///
    /// When the element is absent, the original tree is shared without copying.
    ///
    /// # Complexity
    /// O(log n)
    #[inline]
    #[must_use]
    pub fn remove<Q>(&self, value: &Q) -> Self
    where
        A: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        if !self.contains(value) {
            return self.clone();
        }
        let (new_root, removed) = remove_node(self.root.clone(), value);
        Self {
            root: new_root,
            len: if removed {
                self.len.saturating_sub(1)
            } else {
                self.len
            },
        }
    }

    /// Consuming remove that edits uniquely owned nodes in place and returns
    /// whether the element was present.
    ///
    /// When the element is absent, the original tree is returned untouched.
    ///
    /// # Complexity
    /// O(log n), with zero element clones when the set is uniquely owned.
    #[inline]
    #[must_use]
    pub fn remove_owned<Q>(mut self, value: &Q) -> (Self, bool)
    where
        A: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        if !self.contains(value) {
            return (self, false);
        }
        let (new_root, removed) = remove_node(self.root.take(), value);
        (
            Self {
                root: new_root,
                len: if removed {
                    self.len.saturating_sub(1)
                } else {
                    self.len
                },
            },
            removed,
        )
    }

    /// Get minimum element.
    #[inline]
    #[must_use]
    pub fn min(&self) -> Option<&A> {
        min_node(self.root.as_ref())
    }

    /// Get maximum element.
    #[inline]
    #[must_use]
    pub fn max(&self) -> Option<&A> {
        max_node(self.root.as_ref())
    }

    /// Union of two sets (parallel version, requires `rayon` feature).
    ///
    /// Currently delegates to the sequential merge-join — parallelizing the
    /// in-order merge has not paid off in benchmarks. The signature keeps the
    /// `Send + Sync` bounds so a parallel implementation stays non-breaking.
    #[cfg(feature = "rayon")]
    #[must_use]
    pub fn union_par(&self, other: &Self) -> Self
    where
        A: Send + Sync,
    {
        self.union(other)
    }

    /// Union of two sets.
    ///
    /// This implementation merges the two in-order iterators and then bulk-builds
    /// a balanced tree, avoiding repeated `insert` calls.
    #[must_use]
    pub fn union(&self, other: &Self) -> Self {
        let mut a = self.iter();
        let mut b = other.iter();

        let mut next_a = a.next();
        let mut next_b = b.next();

        let mut out = Vec::with_capacity(self.len.saturating_add(other.len));

        loop {
            match (next_a, next_b) {
                (None, None) => break,
                (Some(x), None) => {
                    out.push(x.clone());
                    out.extend(a.cloned());
                    break;
                }
                (None, Some(y)) => {
                    out.push(y.clone());
                    out.extend(b.cloned());
                    break;
                }
                (Some(x), Some(y)) => match x.cmp(y) {
                    Ordering::Less => {
                        out.push(x.clone());
                        next_a = a.next();
                        next_b = Some(y);
                    }
                    Ordering::Equal => {
                        out.push(x.clone());
                        next_a = a.next();
                        next_b = b.next();
                    }
                    Ordering::Greater => {
                        out.push(y.clone());
                        next_a = Some(x);
                        next_b = b.next();
                    }
                },
            }
        }

        ordset_from_sorted_unique(out)
    }

    /// Intersection of two sets (parallel version, requires `rayon` feature).
    ///
    /// Currently delegates to the sequential merge-join — parallelizing the
    /// in-order merge has not paid off in benchmarks. The signature keeps the
    /// `Send + Sync` bounds so a parallel implementation stays non-breaking.
    #[cfg(feature = "rayon")]
    #[must_use]
    pub fn intersection_par(&self, other: &Self) -> Self
    where
        A: Send + Sync,
    {
        self.intersection(other)
    }

    /// Intersection of two sets.
    ///
    /// Merges the two in-order iterators (like a merge-join) and bulk-builds.
    #[must_use]
    pub fn intersection(&self, other: &Self) -> Self {
        let mut a = self.iter();
        let mut b = other.iter();

        let mut next_a = a.next();
        let mut next_b = b.next();

        let mut out = Vec::with_capacity(core::cmp::min(self.len, other.len));

        while let (Some(x), Some(y)) = (next_a, next_b) {
            match x.cmp(y) {
                Ordering::Less => next_a = a.next(),
                Ordering::Equal => {
                    out.push(x.clone());
                    next_a = a.next();
                    next_b = b.next();
                }
                Ordering::Greater => next_b = b.next(),
            }
        }

        ordset_from_sorted_unique(out)
    }

    /// Difference of two sets (parallel version, requires `rayon` feature).
    ///
    /// Currently delegates to the sequential merge-join — parallelizing the
    /// in-order merge has not paid off in benchmarks. The signature keeps the
    /// `Send + Sync` bounds so a parallel implementation stays non-breaking.
    #[cfg(feature = "rayon")]
    #[must_use]
    pub fn difference_par(&self, other: &Self) -> Self
    where
        A: Send + Sync,
    {
        self.difference(other)
    }

    /// Difference of two sets (self - other).
    ///
    /// Merges the two in-order iterators and bulk-builds.
    #[must_use]
    pub fn difference(&self, other: &Self) -> Self {
        let mut a = self.iter();
        let mut b = other.iter();

        let mut next_a = a.next();
        let mut next_b = b.next();

        let mut out = Vec::with_capacity(self.len);

        while let Some(x) = next_a {
            match next_b {
                None => {
                    out.push(x.clone());
                    out.extend(a.cloned());
                    break;
                }
                Some(y) => match x.cmp(y) {
                    Ordering::Less => {
                        out.push(x.clone());
                        next_a = a.next();
                        next_b = Some(y);
                    }
                    Ordering::Equal => {
                        next_a = a.next();
                        next_b = b.next();
                    }
                    Ordering::Greater => {
                        next_a = Some(x);
                        next_b = b.next();
                    }
                },
            }
        }

        ordset_from_sorted_unique(out)
    }
}

impl<A: Ord> OrdSet<A> {
    /// Check if an element exists.
    ///
    /// # Complexity
    /// O(log n)
    ///
    /// The probe may be any borrowed form of the element type, so an
    /// `OrdSet<String>` can be queried with a `&str` without allocating.
    #[inline]
    pub fn contains<Q>(&self, value: &Q) -> bool
    where
        A: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        contains_node(self.root.as_ref(), value)
    }
}

impl<A> OrdSet<A> {
    /// Iterate over elements in order.
    #[inline]
    pub fn iter(&self) -> OrdSetIter<'_, A> {
        // Pre-size the stack to the AVL tree height (≤ 1.44 log2 n) to
        // avoid reallocation during in-order traversal.
        let stack_cap = if self.len > 1 {
            usize::BITS as usize - self.len.leading_zeros() as usize
        } else {
            0
        };
        OrdSetIter {
            stack: Vec::with_capacity(stack_cap),
            current: self.root.as_ref().map(Arc::as_ref),
        }
    }
}

// ============================================================================
// AVL Tree Operations
// ============================================================================

fn contains_node<A, Q>(node: Option<&Arc<Node<A>>>, value: &Q) -> bool
where
    A: Borrow<Q>,
    Q: Ord + ?Sized,
{
    node.is_some_and(|n| match value.cmp(n.value.borrow()) {
        Ordering::Less => contains_node(n.left.as_ref(), value),
        Ordering::Equal => true,
        Ordering::Greater => contains_node(n.right.as_ref(), value),
    })
}

fn insert_node<A: Ord + Clone>(node: Option<Arc<Node<A>>>, value: A) -> (Arc<Node<A>>, bool) {
    let Some(mut n) = node else {
        return (Arc::new(Node::new(value)), true);
    };
    let inserted = match value.cmp(&n.value) {
        Ordering::Less => {
            let m = Arc::make_mut(&mut n);
            let (new_left, inserted) = insert_node(m.left.take(), value);
            m.left = Some(new_left);
            update_height(m);
            inserted
        }
        Ordering::Equal => return (n, false),
        Ordering::Greater => {
            let m = Arc::make_mut(&mut n);
            let (new_right, inserted) = insert_node(m.right.take(), value);
            m.right = Some(new_right);
            update_height(m);
            inserted
        }
    };
    (balance_arc(n), inserted)
}

fn take_min_node<A: Clone>(node: Arc<Node<A>>) -> (A, Option<Arc<Node<A>>>) {
    let mut n = node;
    let m = Arc::make_mut(&mut n);
    if let Some(left) = m.left.take() {
        let (min_val, new_left) = take_min_node(left);
        m.left = new_left;
        update_height(m);
        (min_val, Some(balance_arc(n)))
    } else {
        let right = m.right.take();
        let node_owned = Arc::unwrap_or_clone(n);
        (node_owned.value, right)
    }
}

fn remove_node<A, Q>(node: Option<Arc<Node<A>>>, value: &Q) -> (Option<Arc<Node<A>>>, bool)
where
    A: Clone + Borrow<Q>,
    Q: Ord + ?Sized,
{
    let Some(mut n) = node else {
        return (None, false);
    };
    match value.cmp(n.value.borrow()) {
        Ordering::Less => {
            let m = Arc::make_mut(&mut n);
            let (new_left, removed) = remove_node(m.left.take(), value);
            if !removed {
                return (Some(n), false);
            }
            m.left = new_left;
            update_height(m);
            (Some(balance_arc(n)), true)
        }
        Ordering::Equal => {
            let m = Arc::make_mut(&mut n);
            match (m.left.take(), m.right.take()) {
                (None, None) => (None, true),
                (Some(l), None) => (Some(l), true),
                (None, Some(r)) => (Some(r), true),
                (Some(l), Some(r)) => {
                    let (succ, new_right) = take_min_node(r);
                    m.value = succ;
                    m.left = Some(l);
                    m.right = new_right;
                    update_height(m);
                    (Some(balance_arc(n)), true)
                }
            }
        }
        Ordering::Greater => {
            let m = Arc::make_mut(&mut n);
            let (new_right, removed) = remove_node(m.right.take(), value);
            if !removed {
                return (Some(n), false);
            }
            m.right = new_right;
            update_height(m);
            (Some(balance_arc(n)), true)
        }
    }
}

fn min_node<A>(node: Option<&Arc<Node<A>>>) -> Option<&A> {
    fn go<A>(n: &Node<A>) -> &A {
        n.left.as_ref().map_or(&n.value, |left| go(left))
    }
    node.map(|n| go(n))
}

fn max_node<A>(node: Option<&Arc<Node<A>>>) -> Option<&A> {
    fn go<A>(n: &Node<A>) -> &A {
        n.right.as_ref().map_or(&n.value, |right| go(right))
    }
    node.map(|n| go(n))
}

fn balance_arc<A: Clone>(node: Arc<Node<A>>) -> Arc<Node<A>> {
    let bf = balance_factor(&node);
    if (-1..=1).contains(&bf) {
        node
    } else {
        balance(Arc::unwrap_or_clone(node))
    }
}

fn balance<A: Clone>(mut node: Node<A>) -> Arc<Node<A>> {
    let bf = balance_factor(&node);

    if bf > 1 {
        if let Some(right) = node.right.take() {
            if balance_factor(&right) < 0 {
                node.right = Some(rotate_right(Arc::unwrap_or_clone(right)));
            } else {
                node.right = Some(right);
            }
        }
        return rotate_left(node);
    }

    if bf < -1 {
        if let Some(left) = node.left.take() {
            if balance_factor(&left) > 0 {
                node.left = Some(rotate_left(Arc::unwrap_or_clone(left)));
            } else {
                node.left = Some(left);
            }
        }
        return rotate_right(node);
    }

    Arc::new(node)
}

fn rotate_left<A: Clone>(mut node: Node<A>) -> Arc<Node<A>> {
    let mut right = Arc::unwrap_or_clone(node.right.take().expect("rotate_left: no right child"));
    let right_left = right.left.take();
    let left_height = height(node.left.as_ref());
    let right_left_height = height(right_left.as_ref());

    node.right = right_left;
    node.height = 1 + core::cmp::max(left_height, right_left_height);

    right.left = Some(Arc::new(node));
    update_height(&mut right);

    Arc::new(right)
}

fn rotate_right<A: Clone>(mut node: Node<A>) -> Arc<Node<A>> {
    let mut left = Arc::unwrap_or_clone(node.left.take().expect("rotate_right: no left child"));
    let left_right = left.right.take();
    let right_height = height(node.right.as_ref());
    let left_right_height = height(left_right.as_ref());

    node.left = left_right;
    node.height = 1 + core::cmp::max(left_right_height, right_height);

    left.right = Some(Arc::new(node));
    update_height(&mut left);

    Arc::new(left)
}

// ============================================================================
// Iterator
// ============================================================================

/// Iterator over set elements.
pub struct OrdSetIter<'a, A> {
    stack: Vec<&'a Node<A>>,
    current: Option<&'a Node<A>>,
}

impl<'a, A> Iterator for OrdSetIter<'a, A> {
    type Item = &'a A;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(node) = self.current {
                self.stack.push(node);
                self.current = node.left.as_ref().map(Arc::as_ref);
            } else {
                let node = self.stack.pop()?;
                self.current = node.right.as_ref().map(Arc::as_ref);
                return Some(&node.value);
            }
        }
    }
}

// ============================================================================
// FromIterator
// ============================================================================

impl<A: Ord> FromIterator<A> for OrdSet<A> {
    fn from_iter<I: IntoIterator<Item = A>>(iter: I) -> Self {
        let mut s = Self::structor();
        s.extend(iter);
        s.finish()
    }
}

impl<'a, A> IntoIterator for &'a OrdSet<A> {
    type Item = &'a A;
    type IntoIter = OrdSetIter<'a, A>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

// ============================================================================
// Serde
// ============================================================================
//
// S1 audit fix: see ord_map.rs's serde section for the full rationale. As
// there, elements serialize as an in-order sequence and rebuild through
// `insert`, so a forged tree shape is unrepresentable.

#[cfg(all(feature = "serde", feature = "alloc"))]
impl<A: serde::Serialize> serde::Serialize for OrdSet<A> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.iter())
    }
}

#[cfg(all(feature = "serde", feature = "alloc"))]
impl<'de, A> serde::Deserialize<'de> for OrdSet<A>
where
    // Mirrors `insert`'s real bounds (`impl<A: Ord + Clone> OrdSet<A>`).
    A: serde::Deserialize<'de> + Ord + Clone,
{
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let items = Vec::<A>::deserialize(d)?;
        Ok(items.into_iter().fold(Self::new(), |s, v| s.insert(v)))
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn test_basic_operations() {
        let set = OrdSet::new().insert(3).insert(1).insert(2);

        assert_eq!(set.len(), 3);
        assert!(set.contains(&1));
        assert!(set.contains(&2));
        assert!(set.contains(&3));
        assert!(!set.contains(&4));
    }

    #[test]
    fn test_duplicates() {
        let set = OrdSet::new().insert(1).insert(1).insert(1);

        assert_eq!(set.len(), 1);
    }

    #[test]
    fn test_remove() {
        let set = OrdSet::new().insert(1).insert(2).insert(3);

        let set = set.remove(&2);
        assert_eq!(set.len(), 2);
        assert!(!set.contains(&2));
    }

    #[test]
    fn test_iteration() {
        let set = OrdSet::new().insert(3).insert(1).insert(2);

        let values: Vec<_> = set.iter().copied().collect();
        assert_eq!(values, vec![1, 2, 3]);
    }

    #[test]
    fn test_structor_builds() {
        let mut s = OrdSet::structor();
        s.push(3);
        s.push(1);
        s.push(2);
        s.push(2);

        let set = s.finish();

        let values: Vec<_> = set.iter().copied().collect();
        assert_eq!(values, vec![1, 2, 3]);
    }

    #[test]
    fn test_set_operations() {
        let a = OrdSet::from_iter([1, 2, 3]);
        let b = OrdSet::from_iter([2, 3, 4]);

        let union: Vec<_> = a.union(&b).iter().copied().collect();
        assert_eq!(union, vec![1, 2, 3, 4]);

        let intersection: Vec<_> = a.intersection(&b).iter().copied().collect();
        assert_eq!(intersection, vec![2, 3]);

        let diff: Vec<_> = a.difference(&b).iter().copied().collect();
        assert_eq!(diff, vec![1]);
    }

    #[test]
    fn test_min_max() {
        let set = OrdSet::from_iter([3, 1, 4, 1, 5, 9, 2, 6]);

        assert_eq!(set.min(), Some(&1));
        assert_eq!(set.max(), Some(&9));
    }
}

#[cfg(all(test, feature = "std"))]
mod ownership_tests {
    use super::*;

    #[derive(Eq, PartialEq, Ord, PartialOrd, Debug)]
    struct Counted(i32);

    std::thread_local! {
        static CLONES: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    impl Clone for Counted {
        fn clone(&self) -> Self {
            CLONES.with(|c| c.set(c.get() + 1));
            Self(self.0)
        }
    }

    fn reset_clones() {
        CLONES.with(|c| c.set(0));
    }

    fn clone_count() -> usize {
        CLONES.with(core::cell::Cell::get)
    }

    fn assert_avl<A: Ord>(node: Option<&Arc<Node<A>>>) -> u8 {
        let Some(n) = node else {
            return 0;
        };
        let hl = assert_avl(n.left.as_ref());
        let hr = assert_avl(n.right.as_ref());
        assert_eq!(n.height, 1 + core::cmp::max(hl, hr));
        let bf = hr.cast_signed() - hl.cast_signed();
        assert!((-1..=1).contains(&bf), "AVL imbalance: {bf}");
        n.height
    }

    #[test]
    fn insert_and_remove_owned_zero_clones_when_unshared() {
        reset_clones();
        let mut set = OrdSet::new();
        for i in 0..500 {
            set = set.insert_owned(Counted(i));
        }
        assert_eq!(clone_count(), 0);
        assert_eq!(set.len(), 500);
        assert_avl(set.root.as_ref());

        for i in 0..250 {
            let (next, removed) = set.remove_owned(&Counted(i * 2));
            assert!(removed);
            set = next;
        }
        assert_eq!(clone_count(), 0);
        assert_eq!(set.len(), 250);
        assert_avl(set.root.as_ref());
    }

    #[test]
    fn shared_snapshot_unchanged_and_absent_remove_shares_root() {
        let mut set = OrdSet::new();
        for i in 0..200 {
            set = set.insert_owned(Counted(i));
        }
        let snapshot = set.clone();

        let (same, removed) = set.remove_owned(&Counted(999));
        assert!(!removed);
        assert!(Arc::ptr_eq(
            same.root.as_ref().unwrap(),
            snapshot.root.as_ref().unwrap()
        ));

        reset_clones();
        let updated = same.insert_owned(Counted(200));
        let shared_clones = clone_count();
        assert!(
            shared_clones > 0 && shared_clones <= 20,
            "clones={shared_clones}"
        );
        assert_eq!(snapshot.len(), 200);
        assert!(!snapshot.contains(&Counted(200)));
        assert_eq!(updated.len(), 201);
        assert!(updated.contains(&Counted(200)));
        assert_avl(snapshot.root.as_ref());
        assert_avl(updated.root.as_ref());
    }
}

#[cfg(all(test, feature = "serde"))]
mod serde_tests {
    use super::*;

    #[test]
    fn serde_roundtrip_set() {
        let s = (0..1000).fold(OrdSet::new(), |s, i| s.insert(i));
        let json = serde_json::to_string(&s).unwrap();
        let back: OrdSet<i32> = serde_json::from_str(&json).unwrap();
        assert_eq!(s, back);
    }

    /// S1 regression: attacker-shaped input can no longer dictate tree
    /// structure (depth/height/ordering) — only elements.
    #[test]
    fn serde_input_cannot_forge_structure() {
        let back: OrdSet<i32> = serde_json::from_str("[3,1,2]").unwrap();
        assert!(back.contains(&1));
        assert!(back.contains(&2));
        assert!(back.contains(&3));
    }

    /// S1 regression: a large input must deserialize without overflowing the
    /// stack (rebuilt via `insert`, one AVL rotation at a time).
    #[test]
    fn serde_deep_input_no_overflow() {
        let json = serde_json::to_string(&(0..100_000u32).collect::<Vec<_>>()).unwrap();
        let s: OrdSet<u32> = serde_json::from_str(&json).unwrap();
        assert_eq!(s.len(), 100_000);
    }
}
