//! # Persistent Ordered Map
//!
//! A persistent ordered map using a balanced binary search tree.
//!
//! # Ownership and sharing
//!
//! The borrowing operations (`insert`, `remove`) keep `self` and copy the
//! search path. The consuming operations (`insert_owned`, `remove_owned`,
//! `adjust`) edit nodes this map owns alone in place, so a map that no other
//! snapshot shares is updated without cloning any key or value. Nodes shared
//! with a retained snapshot are path-copied first (O(log n) entry clones),
//! and the snapshot never changes. Removing an absent key shares the
//! original tree instead of copying a path.
//!
//! ```
//! use ordofp_core::pfds::OrdMap;
//!
//! let mut map = OrdMap::new();
//! for i in 0..100 {
//!     map = map.insert_owned(i, i * i); // unshared: edited in place
//! }
//! let snapshot = map.clone();
//! let (map, removed) = map.remove_owned(&7); // shared: path-copied
//! assert_eq!(removed, Some(49));
//! assert_eq!(snapshot.get(&7), Some(&49)); // the snapshot is unchanged
//! assert_eq!(map.adjust(&8, |v| v + 1).get(&8), Some(&65));
//! ```

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::borrow::Borrow;
use core::cmp::Ordering;
use core::fmt;
use core::iter::FromIterator;

// ============================================================================
// OrdMap
// ============================================================================

/// A persistent ordered map with O(log n) operations.
///
/// # Example
/// ```
/// use ordofp_core::pfds::OrdMap;
///
/// let map = OrdMap::new()
///     .insert("b", 2)
///     .insert("a", 1)
///     .insert("c", 3);
///
/// assert_eq!(map.get(&"b"), Some(&2));
/// assert_eq!(map.len(), 3);
/// ```
pub struct OrdMap<K, V> {
    root: Option<Arc<Node<K, V>>>,
    len: usize,
}

struct Node<K, V> {
    key: K,
    value: V,
    left: Option<Arc<Self>>,
    right: Option<Arc<Self>>,
    height: u8,
}

impl<K: Clone, V: Clone> Clone for Node<K, V> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            value: self.value.clone(),
            left: self.left.clone(),
            right: self.right.clone(),
            height: self.height,
        }
    }
}

impl<K, V> Node<K, V> {
    const fn new(key: K, value: V) -> Self {
        Self {
            key,
            value,
            left: None,
            right: None,
            height: 1,
        }
    }
}

fn height<K, V>(node: Option<&Arc<Node<K, V>>>) -> u8 {
    node.map_or(0, |n| n.height)
}

fn balance_factor<K, V>(node: &Node<K, V>) -> i8 {
    height(node.right.as_ref()).cast_signed() - height(node.left.as_ref()).cast_signed()
}

fn update_height<K, V>(node: &mut Node<K, V>) {
    node.height = 1 + core::cmp::max(height(node.left.as_ref()), height(node.right.as_ref()));
}

fn build_balanced_from_sorted_iter<K, V, I>(
    iter: &mut I,
    len: usize,
) -> (Option<Arc<Node<K, V>>>, u8)
where
    I: Iterator<Item = (K, V)>,
{
    if len == 0 {
        return (None, 0);
    }

    let left_len = len / 2;
    let right_len = len - left_len - 1;

    let (left, hl) = build_balanced_from_sorted_iter(iter, left_len);
    let (key, value) = iter.next().expect("iterator length mismatch");
    let (right, hr) = build_balanced_from_sorted_iter(iter, right_len);

    let height = 1 + core::cmp::max(hl, hr);

    (
        Some(Arc::new(Node {
            key,
            value,
            left,
            right,
            height,
        })),
        height,
    )
}

fn ordmap_from_sorted_unique<K, V>(entries: Vec<(K, V)>) -> OrdMap<K, V> {
    let len = entries.len();
    let mut iter = entries.into_iter();
    let (root, _) = build_balanced_from_sorted_iter(&mut iter, len);
    OrdMap { root, len }
}

/// Batch builder for [`OrdMap`] (*structor* = builder).
///
/// Accumulates key-value pairs in a plain `Vec`, then sorts, deduplicates
/// (last insertion wins), and constructs a perfectly balanced persistent map
/// in one pass on `finish`. This is O(n log n) total, versus O(n log n) with
/// far higher constants for n successive persistent inserts, because no
/// intermediate tree versions are allocated.
pub struct OrdMapStructor<K, V> {
    entries: Vec<(K, V)>,
}

impl<K, V> Default for OrdMapStructor<K, V> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> OrdMapStructor<K, V> {
    /// Create an empty builder with no pre-allocated capacity.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Create an empty builder pre-allocating space for `capacity` entries.
    ///
    /// Use this when the number of entries is known in advance to avoid
    /// repeated reallocations during [`insert`](Self::insert) calls.
    #[inline]
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: Vec::with_capacity(capacity),
        }
    }

    /// Stage a key-value pair for inclusion in the final [`OrdMap`].
    ///
    /// If the same key is inserted more than once, the last value wins
    /// when [`finish`](OrdMapStructor::finish) is called.
    #[inline]
    pub fn insert(&mut self, key: K, value: V) {
        self.entries.push((key, value));
    }

    /// Stage all key-value pairs from `iter` for inclusion in the final [`OrdMap`].
    ///
    /// Equivalent to calling [`insert`](Self::insert) for each item.
    #[inline]
    pub fn extend<I>(&mut self, iter: I)
    where
        I: IntoIterator<Item = (K, V)>,
    {
        self.entries.extend(iter);
    }
}

impl<K: Ord, V> OrdMapStructor<K, V> {
    /// Consume the builder and produce a balanced [`OrdMap`].
    ///
    /// Entries are sorted by key and deduplicated: if the same key was
    /// inserted multiple times, the last value wins. The resulting tree is
    /// height-balanced so all subsequent O(log n) operations are efficient.
    #[inline]
    #[must_use]
    pub fn finish(mut self) -> OrdMap<K, V> {
        self.entries.sort_by(|(k1, _), (k2, _)| k1.cmp(k2));

        let mut unique: Vec<(K, V)> = Vec::with_capacity(self.entries.len());
        for (k, v) in self.entries {
            if let Some((last_k, last_v)) = unique.last_mut()
                && Ordering::Equal == (*last_k).cmp(&k)
            {
                *last_v = v;
                continue;
            }
            unique.push((k, v));
        }

        ordmap_from_sorted_unique(unique)
    }

    /// Finish building with parallel sort (requires `rayon` feature).
    ///
    /// Uses Rayon for parallel sorting when the entry count is large.
    #[cfg(feature = "rayon")]
    #[inline]
    #[must_use]
    pub fn finish_par(mut self) -> OrdMap<K, V>
    where
        K: Send,
        V: Send,
    {
        use rayon::prelude::*;

        // Use parallel sort for large collections
        if self.entries.len() > 1024 {
            self.entries.par_sort_by(|(k1, _), (k2, _)| k1.cmp(k2));
        } else {
            self.entries.sort_by(|(k1, _), (k2, _)| k1.cmp(k2));
        }

        let mut unique: Vec<(K, V)> = Vec::with_capacity(self.entries.len());
        for (k, v) in self.entries {
            if let Some((last_k, last_v)) = unique.last_mut()
                && Ordering::Equal == (*last_k).cmp(&k)
            {
                *last_v = v;
                continue;
            }
            unique.push((k, v));
        }

        ordmap_from_sorted_unique(unique)
    }
}

impl<K, V> Clone for OrdMap<K, V> {
    fn clone(&self) -> Self {
        Self {
            root: self.root.clone(),
            len: self.len,
        }
    }
}

impl<K: fmt::Debug, V: fmt::Debug> fmt::Debug for OrdMap<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<K, V> Default for OrdMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: PartialEq, V: PartialEq> PartialEq for OrdMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        if self.len != other.len {
            return false;
        }
        self.iter()
            .zip(other.iter())
            .all(|((k1, v1), (k2, v2))| k1 == k2 && v1 == v2)
    }
}

impl<K: Eq, V: Eq> Eq for OrdMap<K, V> {}

impl<K, V> OrdMap<K, V> {
    /// Create an empty map.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self { root: None, len: 0 }
    }

    /// Check if the map is empty.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Get the number of entries.
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Create a builder for constructing an `OrdMap` from an unsorted collection of entries.
    ///
    /// The returned [`OrdMapStructor`] accumulates key-value pairs via
    /// [`insert`](OrdMapStructor::insert) and then sorts and deduplicates them
    /// when [`finish`](OrdMapStructor::finish) is called.  Duplicate keys are
    /// resolved by keeping the last inserted value.
    ///
    /// # Example
    ///
    /// ```rust
    /// use ordofp_core::pfds::OrdMap;
    ///
    /// let mut structor = OrdMap::structor();
    /// structor.insert("b", 2);
    /// structor.insert("a", 1);
    /// let map = structor.finish();
    ///
    /// assert_eq!(map.get(&"a"), Some(&1));
    /// assert_eq!(map.get(&"b"), Some(&2));
    /// ```
    #[inline]
    #[must_use]
    pub const fn structor() -> OrdMapStructor<K, V> {
        OrdMapStructor::new()
    }
}

impl<K: Ord + Clone, V: Clone> OrdMap<K, V> {
    /// Insert a key-value pair.
    ///
    /// # Complexity
    /// O(log n)
    #[inline]
    #[must_use]
    pub fn insert(&self, key: K, value: V) -> Self {
        let (new_root, inserted) = insert_node(self.root.clone(), key, value);
        Self {
            root: Some(new_root),
            len: if inserted { self.len + 1 } else { self.len },
        }
    }

    /// Remove a key.
    ///
    /// The key may be any borrowed form of the key type (e.g. `&str` for
    /// `String` keys), avoiding an owned-key allocation for the probe.
    ///
    /// # Complexity
    /// O(log n)
    #[inline]
    #[must_use]
    pub fn remove<Q>(&self, key: &Q) -> Self
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        // An absent key leaves the map unchanged: share it rather than
        // path-copying a search path that ends nowhere.
        if !self.contains_key(key) {
            return self.clone();
        }
        let (new_root, removed) = remove_node(self.root.clone(), key);
        Self {
            root: new_root,
            len: if removed.is_some() {
                self.len.saturating_sub(1)
            } else {
                self.len
            },
        }
    }

    /// Insert a key-value pair, consuming the map.
    ///
    /// Nodes this map owns alone are edited in place, so an unshared map
    /// clones no keys or values; nodes shared with another snapshot are
    /// path-copied (O(log n) entry clones) and that snapshot is unchanged.
    ///
    /// # Complexity
    /// O(log n)
    #[inline]
    #[must_use]
    pub fn insert_owned(mut self, key: K, value: V) -> Self {
        let (new_root, inserted) = insert_node(self.root.take(), key, value);
        Self {
            root: Some(new_root),
            len: if inserted { self.len + 1 } else { self.len },
        }
    }

    /// Remove a key, consuming the map, and return the removed value.
    ///
    /// The value is moved out when this map owned its node alone and cloned
    /// when the node is shared with another snapshot; see
    /// [`insert_owned`](Self::insert_owned) for the sharing rule.
    ///
    /// # Complexity
    /// O(log n)
    #[inline]
    #[must_use]
    pub fn remove_owned<Q>(mut self, key: &Q) -> (Self, Option<V>)
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        if !self.contains_key(key) {
            return (self, None);
        }
        let (new_root, removed) = remove_node(self.root.take(), key);
        let removed = removed.map(|entry| entry.into_entry().1);
        let len = if removed.is_some() {
            self.len.saturating_sub(1)
        } else {
            self.len
        };
        (
            Self {
                root: new_root,
                len,
            },
            removed,
        )
    }

    /// Replace the value under `key` with `f(value)`, consuming the map. An
    /// absent key leaves the map unchanged and `f` is not called.
    ///
    /// On an unshared path the value is moved into `f` and nothing is
    /// cloned; see [`insert_owned`](Self::insert_owned) for the sharing rule.
    ///
    /// # Complexity
    /// O(log n)
    #[inline]
    #[must_use]
    pub fn adjust<Q, F>(mut self, key: &Q, f: F) -> Self
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
        F: FnOnce(V) -> V,
    {
        if !self.contains_key(key) {
            return self;
        }
        Self {
            root: self.root.take().map(|root| adjust_node(root, key, f)),
            len: self.len,
        }
    }

    /// Get minimum key-value pair.
    #[inline]
    #[must_use]
    pub fn min(&self) -> Option<(&K, &V)> {
        min_node(self.root.as_ref())
    }

    /// Get maximum key-value pair.
    #[inline]
    #[must_use]
    pub fn max(&self) -> Option<(&K, &V)> {
        max_node(self.root.as_ref())
    }

    /// Union of two maps (requires `rayon` feature for parallel merge).
    ///
    /// When keys conflict, values from `other` take precedence.
    ///
    /// Currently delegates to the sequential merge-join — the previous "large
    /// input" branch duplicated the same sequential merge inline and no
    /// parallel implementation has paid off in benchmarks. The signature keeps
    /// the `Send + Sync` bounds so a parallel implementation stays non-breaking.
    #[cfg(feature = "rayon")]
    #[must_use]
    pub fn union_par(&self, other: &Self) -> Self
    where
        K: Send + Sync,
        V: Send + Sync,
    {
        self.union(other)
    }

    /// Sequential union (fallback for small maps).
    #[must_use]
    pub fn union(&self, other: &Self) -> Self {
        let mut result = Vec::with_capacity(self.len().saturating_add(other.len()));
        let mut self_iter = self.iter();
        let mut other_iter = other.iter();

        let mut self_next = self_iter.next();
        let mut other_next = other_iter.next();

        loop {
            match (self_next, other_next) {
                (Some((k1, v1)), Some((k2, v2))) => match k1.cmp(k2) {
                    Ordering::Less => {
                        result.push((k1.clone(), v1.clone()));
                        self_next = self_iter.next();
                    }
                    Ordering::Equal => {
                        result.push((k2.clone(), v2.clone()));
                        self_next = self_iter.next();
                        other_next = other_iter.next();
                    }
                    Ordering::Greater => {
                        result.push((k2.clone(), v2.clone()));
                        other_next = other_iter.next();
                    }
                },
                (Some((k, v)), None) => {
                    result.push((k.clone(), v.clone()));
                    result.extend(self_iter.map(|(k, v)| (k.clone(), v.clone())));
                    break;
                }
                (None, Some((k, v))) => {
                    result.push((k.clone(), v.clone()));
                    result.extend(other_iter.map(|(k, v)| (k.clone(), v.clone())));
                    break;
                }
                (None, None) => break,
            }
        }

        ordmap_from_sorted_unique(result)
    }

    /// Intersection of two maps (requires `rayon` feature for parallel merge).
    ///
    /// Currently delegates to the sequential merge-join — the previous "large
    /// input" branch duplicated the same sequential merge inline and no
    /// parallel implementation has paid off in benchmarks. The signature keeps
    /// the `Send + Sync` bounds so a parallel implementation stays non-breaking.
    #[cfg(feature = "rayon")]
    #[must_use]
    pub fn intersection_par(&self, other: &Self) -> Self
    where
        K: Send + Sync,
        V: Send + Sync,
    {
        self.intersection(other)
    }

    /// Sequential intersection (fallback for small maps).
    #[must_use]
    pub fn intersection(&self, other: &Self) -> Self {
        let mut result = Vec::with_capacity(self.len().min(other.len()));
        let mut self_iter = self.iter();
        let mut other_iter = other.iter();

        let mut self_next = self_iter.next();
        let mut other_next = other_iter.next();

        while let (Some((k1, v1)), Some((k2, _))) = (self_next, other_next) {
            match k1.cmp(k2) {
                Ordering::Less => {
                    self_next = self_iter.next();
                }
                Ordering::Equal => {
                    result.push((k1.clone(), v1.clone()));
                    self_next = self_iter.next();
                    other_next = other_iter.next();
                }
                Ordering::Greater => {
                    other_next = other_iter.next();
                }
            }
        }

        ordmap_from_sorted_unique(result)
    }

    /// Difference (keys in self but not in other) (requires `rayon` feature for parallel merge).
    ///
    /// Currently delegates to the sequential merge-join — the previous "large
    /// input" branch duplicated the same sequential merge inline and no
    /// parallel implementation has paid off in benchmarks. The signature keeps
    /// the `Send + Sync` bounds so a parallel implementation stays non-breaking.
    #[cfg(feature = "rayon")]
    #[must_use]
    pub fn difference_par(&self, other: &Self) -> Self
    where
        K: Send + Sync,
        V: Send + Sync,
    {
        self.difference(other)
    }

    /// Sequential difference (fallback for small maps).
    #[must_use]
    pub fn difference(&self, other: &Self) -> Self {
        let mut result = Vec::with_capacity(self.len());
        let mut self_iter = self.iter();
        let mut other_iter = other.iter();

        let mut self_next = self_iter.next();
        let mut other_next = other_iter.next();

        loop {
            match (self_next, other_next) {
                (Some((k1, v1)), Some((k2, _))) => match k1.cmp(k2) {
                    Ordering::Less => {
                        result.push((k1.clone(), v1.clone()));
                        self_next = self_iter.next();
                    }
                    Ordering::Equal => {
                        self_next = self_iter.next();
                        other_next = other_iter.next();
                    }
                    Ordering::Greater => {
                        other_next = other_iter.next();
                    }
                },
                (Some((k, v)), None) => {
                    result.push((k.clone(), v.clone()));
                    result.extend(self_iter.map(|(k, v)| (k.clone(), v.clone())));
                    break;
                }
                (None, _) => break,
            }
        }

        ordmap_from_sorted_unique(result)
    }
}

impl<K: Ord, V> OrdMap<K, V> {
    /// Get a value by key.
    ///
    /// The key may be any borrowed form of the map's key type, so an
    /// `OrdMap<String, V>` can be queried with a `&str` without allocating an
    /// owned key — matching `std::collections::BTreeMap::get`.
    ///
    /// # Complexity
    /// O(log n)
    #[inline]
    pub fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        get_node(self.root.as_ref(), key)
    }

    /// Check if a key exists.
    ///
    /// Accepts any borrowed form of the key type (e.g. `&str` for `String`
    /// keys), avoiding an owned-key allocation per query.
    #[inline]
    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.get(key).is_some()
    }
}

impl<K, V> OrdMap<K, V> {
    /// Iterate over key-value pairs in order.
    #[inline]
    pub fn iter(&self) -> OrdMapIter<'_, K, V> {
        // Pre-size the stack to the AVL tree height (≤ 1.44 log2 n) to
        // avoid reallocation during in-order traversal.
        let stack_cap = if self.len > 1 {
            usize::BITS as usize - self.len.leading_zeros() as usize
        } else {
            0
        };
        OrdMapIter {
            stack: Vec::with_capacity(stack_cap),
            current: self.root.as_ref().map(Arc::as_ref),
        }
    }

    /// Iterate over keys in order.
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(k, _)| k)
    }

    /// Iterate over values in order.
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, v)| v)
    }
}

// ============================================================================
// AVL Tree Operations
// ============================================================================

fn get_node<'a, K, V, Q>(node: Option<&'a Arc<Node<K, V>>>, key: &Q) -> Option<&'a V>
where
    K: Borrow<Q>,
    Q: Ord + ?Sized,
{
    let n = node?;
    match key.cmp(n.key.borrow()) {
        Ordering::Less => get_node(n.left.as_ref(), key),
        Ordering::Equal => Some(&n.value),
        Ordering::Greater => get_node(n.right.as_ref(), key),
    }
}

/// Rebalance a node that may be off by one level. A node already within AVL
/// bounds is returned as is, so a uniquely owned path neither allocates nor
/// clones.
fn rebalance<K: Clone, V: Clone>(node: Arc<Node<K, V>>) -> Arc<Node<K, V>> {
    if (-1..=1).contains(&balance_factor(&node)) {
        node
    } else {
        balance(Arc::unwrap_or_clone(node))
    }
}

/// A (possibly empty) shared subtree.
type Arbor<K, V> = Option<Arc<Node<K, V>>>;

/// An entry taken out of the tree: owned outright when its node was owned
/// only by this tree, otherwise still shared (its key and value are cloned
/// only if the caller asks for them).
enum Ablatum<K, V> {
    Owned(K, V),
    Shared(Arc<Node<K, V>>),
}

impl<K: Clone, V: Clone> Ablatum<K, V> {
    fn into_entry(self) -> (K, V) {
        match self {
            Self::Owned(k, v) => (k, v),
            Self::Shared(node) => match Arc::try_unwrap(node) {
                Ok(Node { key, value, .. }) => (key, value),
                Err(node) => (node.key.clone(), node.value.clone()),
            },
        }
    }
}

// Ownership-aware updates: every recursive edit goes through `Arc::make_mut`,
// which edits a node owned only by this tree in place and path-copies a node
// shared with another snapshot. Consuming operations on an unshared map
// therefore clone no keys or values; borrowing ones (which keep `self`) copy
// the search path exactly as before.
fn insert_node<K: Ord + Clone, V: Clone>(
    node: Option<Arc<Node<K, V>>>,
    key: K,
    value: V,
) -> (Arc<Node<K, V>>, bool) {
    let Some(mut n) = node else {
        return (Arc::new(Node::new(key, value)), true);
    };
    let inserted = match key.cmp(&n.key) {
        Ordering::Less => {
            let m = Arc::make_mut(&mut n);
            let (new_left, inserted) = insert_node(m.left.take(), key, value);
            m.left = Some(new_left);
            update_height(m);
            inserted
        }
        Ordering::Greater => {
            let m = Arc::make_mut(&mut n);
            let (new_right, inserted) = insert_node(m.right.take(), key, value);
            m.right = Some(new_right);
            update_height(m);
            inserted
        }
        Ordering::Equal => {
            // Replacing the entry: never clone the old key and value just to
            // overwrite them.
            if let Some(m) = Arc::get_mut(&mut n) {
                m.key = key;
                m.value = value;
            } else {
                n = Arc::new(Node {
                    key,
                    value,
                    left: n.left.clone(),
                    right: n.right.clone(),
                    height: n.height,
                });
            }
            false
        }
    };
    (rebalance(n), inserted)
}

fn remove_node<K, V, Q>(
    node: Option<Arc<Node<K, V>>>,
    key: &Q,
) -> (Arbor<K, V>, Option<Ablatum<K, V>>)
where
    K: Clone + Borrow<Q>,
    V: Clone,
    Q: Ord + ?Sized,
{
    let Some(mut n) = node else {
        return (None, None);
    };
    match key.cmp(n.key.borrow()) {
        Ordering::Less => {
            let m = Arc::make_mut(&mut n);
            let (new_left, removed) = remove_node(m.left.take(), key);
            m.left = new_left;
            update_height(m);
            (Some(rebalance(n)), removed)
        }
        Ordering::Greater => {
            let m = Arc::make_mut(&mut n);
            let (new_right, removed) = remove_node(m.right.take(), key);
            m.right = new_right;
            update_height(m);
            (Some(rebalance(n)), removed)
        }
        Ordering::Equal => {
            if n.left.is_some() && n.right.is_some() {
                // Replace with the in-order successor taken from the right
                // subtree; the old entry is what this call removes.
                if let Some(m) = Arc::get_mut(&mut n) {
                    let right = m.right.take().expect("checked: right child present");
                    let (new_right, successor) = remove_min(right);
                    let (succ_key, succ_value) = successor.into_entry();
                    let old_key = core::mem::replace(&mut m.key, succ_key);
                    let old_value = core::mem::replace(&mut m.value, succ_value);
                    m.right = new_right;
                    update_height(m);
                    (Some(rebalance(n)), Some(Ablatum::Owned(old_key, old_value)))
                } else {
                    let right = n.right.clone().expect("checked: right child present");
                    let (new_right, successor) = remove_min(right);
                    let (succ_key, succ_value) = successor.into_entry();
                    let mut replacement = Node {
                        key: succ_key,
                        value: succ_value,
                        left: n.left.clone(),
                        right: new_right,
                        height: 0,
                    };
                    update_height(&mut replacement);
                    (
                        Some(rebalance(Arc::new(replacement))),
                        Some(Ablatum::Shared(n)),
                    )
                }
            } else {
                // At most one child: it takes this node's place.
                match Arc::try_unwrap(n) {
                    Ok(Node {
                        key,
                        value,
                        left,
                        right,
                        ..
                    }) => (left.or(right), Some(Ablatum::Owned(key, value))),
                    Err(shared) => (
                        shared.left.clone().or_else(|| shared.right.clone()),
                        Some(Ablatum::Shared(shared)),
                    ),
                }
            }
        }
    }
}

/// Remove the minimum entry of a non-empty subtree.
fn remove_min<K: Clone, V: Clone>(mut n: Arc<Node<K, V>>) -> (Arbor<K, V>, Ablatum<K, V>) {
    if n.left.is_none() {
        return match Arc::try_unwrap(n) {
            Ok(Node {
                key, value, right, ..
            }) => (right, Ablatum::Owned(key, value)),
            Err(shared) => (shared.right.clone(), Ablatum::Shared(shared)),
        };
    }
    let m = Arc::make_mut(&mut n);
    let left = m.left.take().expect("checked: left child present");
    let (new_left, min) = remove_min(left);
    m.left = new_left;
    update_height(m);
    (Some(rebalance(n)), min)
}

/// Replace the value under `key` with `f(value)`; shape is unchanged. The
/// caller has already checked that the key is present.
fn adjust_node<K, V, Q, F>(mut n: Arc<Node<K, V>>, key: &Q, f: F) -> Arc<Node<K, V>>
where
    K: Clone + Borrow<Q>,
    V: Clone,
    Q: Ord + ?Sized,
    F: FnOnce(V) -> V,
{
    match key.cmp(n.key.borrow()) {
        Ordering::Less => {
            let m = Arc::make_mut(&mut n);
            let left = m.left.take().expect("key present in the left subtree");
            m.left = Some(adjust_node(left, key, f));
            n
        }
        Ordering::Greater => {
            let m = Arc::make_mut(&mut n);
            let right = m.right.take().expect("key present in the right subtree");
            m.right = Some(adjust_node(right, key, f));
            n
        }
        Ordering::Equal => match Arc::try_unwrap(n) {
            Ok(Node {
                key,
                value,
                left,
                right,
                height,
            }) => Arc::new(Node {
                key,
                value: f(value),
                left,
                right,
                height,
            }),
            Err(shared) => Arc::new(Node {
                key: shared.key.clone(),
                value: f(shared.value.clone()),
                left: shared.left.clone(),
                right: shared.right.clone(),
                height: shared.height,
            }),
        },
    }
}

fn min_node<K, V>(node: Option<&Arc<Node<K, V>>>) -> Option<(&K, &V)> {
    fn go<K, V>(n: &Node<K, V>) -> (&K, &V) {
        n.left.as_ref().map_or((&n.key, &n.value), |left| go(left))
    }
    node.map(|n| go(n))
}

fn max_node<K, V>(node: Option<&Arc<Node<K, V>>>) -> Option<(&K, &V)> {
    fn go<K, V>(n: &Node<K, V>) -> (&K, &V) {
        n.right
            .as_ref()
            .map_or((&n.key, &n.value), |right| go(right))
    }
    node.map(|n| go(n))
}

fn balance<K: Clone, V: Clone>(mut node: Node<K, V>) -> Arc<Node<K, V>> {
    let bf = balance_factor(&node);

    if bf > 1 {
        // Right heavy
        if let Some(right) = node.right.take() {
            let right_node = Arc::try_unwrap(right).unwrap_or_else(|arc| (*arc).clone());
            if balance_factor(&right_node) < 0 {
                // Right-Left case
                node.right = Some(rotate_right(right_node));
            } else {
                node.right = Some(Arc::new(right_node));
            }
        }
        return rotate_left(node);
    }

    if bf < -1 {
        // Left heavy
        if let Some(left) = node.left.take() {
            let left_node = Arc::try_unwrap(left).unwrap_or_else(|arc| (*arc).clone());
            if balance_factor(&left_node) > 0 {
                // Left-Right case
                node.left = Some(rotate_left(left_node));
            } else {
                node.left = Some(Arc::new(left_node));
            }
        }
        return rotate_right(node);
    }

    Arc::new(node)
}

fn rotate_left<K: Clone, V: Clone>(mut node: Node<K, V>) -> Arc<Node<K, V>> {
    // A uniquely owned child is moved, a shared one copied.
    let right = Arc::unwrap_or_clone(node.right.take().expect("rotate_left: no right child"));
    let right_left = right.left;
    let right_right = right.right;
    let left_height = height(node.left.as_ref());
    let right_left_height = height(right_left.as_ref());

    let new_left = Node {
        key: node.key,
        value: node.value,
        left: node.left,
        right: right_left,
        height: 1 + core::cmp::max(left_height, right_left_height),
    };

    let mut new_root = Node {
        key: right.key,
        value: right.value,
        left: Some(Arc::new(new_left)),
        right: right_right,
        height: 0,
    };
    update_height(&mut new_root);

    Arc::new(new_root)
}

fn rotate_right<K: Clone, V: Clone>(mut node: Node<K, V>) -> Arc<Node<K, V>> {
    let left = Arc::unwrap_or_clone(node.left.take().expect("rotate_right: no left child"));
    let left_left = left.left;
    let left_right = left.right;
    let right_height = height(node.right.as_ref());
    let left_right_height = height(left_right.as_ref());

    let new_right = Node {
        key: node.key,
        value: node.value,
        left: left_right,
        right: node.right,
        height: 1 + core::cmp::max(left_right_height, right_height),
    };

    let mut new_root = Node {
        key: left.key,
        value: left.value,
        left: left_left,
        right: Some(Arc::new(new_right)),
        height: 0,
    };
    update_height(&mut new_root);

    Arc::new(new_root)
}

// ============================================================================
// Iterator
// ============================================================================

/// Iterator over map entries.
pub struct OrdMapIter<'a, K, V> {
    stack: Vec<&'a Node<K, V>>,
    current: Option<&'a Node<K, V>>,
}

impl<'a, K, V> Iterator for OrdMapIter<'a, K, V> {
    type Item = (&'a K, &'a V);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(node) = self.current {
                self.stack.push(node);
                self.current = node.left.as_ref().map(Arc::as_ref);
            } else {
                let node = self.stack.pop()?;
                self.current = node.right.as_ref().map(Arc::as_ref);
                return Some((&node.key, &node.value));
            }
        }
    }
}

// ============================================================================
// FromIterator
// ============================================================================

impl<K: Ord, V> FromIterator<(K, V)> for OrdMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        let mut s = Self::structor();
        s.extend(iter);
        s.finish()
    }
}

impl<'a, K, V> IntoIterator for &'a OrdMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = OrdMapIter<'a, K, V>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

// ============================================================================
// Serde
// ============================================================================
//
// S1 audit fix: the tree used to derive Serialize/Deserialize directly on
// `Node`, so an attacker-supplied payload could dictate `left`/`right`/
// `height` fields directly — unbounded recursion (stack-overflow DoS) and
// forged AVL invariants. Instead we serialize as an in-order entry sequence
// (depth O(log n), via the existing iterator) and deserialize by rebuilding
// through `insert`, so a forged tree shape is unrepresentable.

#[cfg(all(feature = "serde", feature = "alloc"))]
impl<K: serde::Serialize, V: serde::Serialize> serde::Serialize for OrdMap<K, V> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.iter())
    }
}

#[cfg(all(feature = "serde", feature = "alloc"))]
impl<'de, K, V> serde::Deserialize<'de> for OrdMap<K, V>
where
    // Mirrors `insert`'s real bounds (`impl<K: Ord + Clone, V: Clone> OrdMap<K, V>`).
    K: serde::Deserialize<'de> + Ord + Clone,
    V: serde::Deserialize<'de> + Clone,
{
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let entries = Vec::<(K, V)>::deserialize(d)?;
        Ok(entries
            .into_iter()
            .fold(Self::new(), |m, (k, v)| m.insert(k, v)))
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    // ------------------------------------------------------------------
    // Ownership: unique nodes are reused, shared nodes are path-copied.
    // ------------------------------------------------------------------

    std::thread_local! {
        static CLONES: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    /// A key or value that counts its clones on the current test thread.
    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Counted(u32);

    impl Clone for Counted {
        fn clone(&self) -> Self {
            CLONES.with(|c| c.set(c.get() + 1));
            Self(self.0)
        }
    }

    fn clones_during<R>(f: impl FnOnce() -> R) -> (R, usize) {
        let before = CLONES.with(core::cell::Cell::get);
        let out = f();
        (out, CLONES.with(core::cell::Cell::get) - before)
    }

    /// AVL balance, stored heights and key order; returns the height.
    fn check_avl<K: Ord, V>(node: Option<&Arc<Node<K, V>>>) -> u8 {
        node.map_or(0, |n| {
            if let Some(l) = &n.left {
                assert!(l.key < n.key, "left key out of order");
            }
            if let Some(r) = &n.right {
                assert!(r.key > n.key, "right key out of order");
            }
            let lh = check_avl(n.left.as_ref());
            let rh = check_avl(n.right.as_ref());
            assert!((i16::from(rh) - i16::from(lh)).abs() <= 1, "AVL broken");
            assert_eq!(n.height, 1 + lh.max(rh), "stored height out of sync");
            n.height
        })
    }

    fn entries(map: &OrdMap<Counted, Counted>) -> Vec<(u32, u32)> {
        map.iter().map(|(k, v)| (k.0, v.0)).collect()
    }

    #[test]
    fn consuming_updates_of_an_unshared_map_clone_nothing() {
        let (map, clones) = clones_during(|| {
            let mut map = OrdMap::new();
            for i in 0..2_000_u32 {
                map = map.insert_owned(Counted(i.wrapping_mul(2_654_435_761) % 5_000), Counted(i));
            }
            for i in (0..5_000).step_by(3) {
                map = map.adjust(&Counted(i), |Counted(v)| Counted(v + 1));
            }
            for i in (0..5_000).step_by(2) {
                let (next, _removed) = map.remove_owned(&Counted(i));
                map = next;
            }
            map
        });
        assert_eq!(clones, 0, "an unshared map must be edited in place");
        check_avl(map.root.as_ref());
        assert_eq!(map.len(), map.iter().count());
    }

    #[test]
    fn remove_owned_moves_the_value_out_of_an_unshared_map() {
        let map = (0..64).fold(OrdMap::new(), |m, i| {
            m.insert_owned(Counted(i), Counted(i * 10))
        });
        let ((map, removed), clones) = clones_during(|| map.remove_owned(&Counted(31)));
        assert_eq!(removed, Some(Counted(310)));
        assert_eq!(clones, 0);
        assert_eq!(map.len(), 63);
        assert_eq!(map.get(&Counted(31)), None);
        let (map, missing) = map.remove_owned(&Counted(999));
        assert_eq!((map.len(), missing), (63, None));
    }

    #[test]
    fn shared_nodes_are_path_copied_and_the_snapshot_is_unchanged() {
        let base = (0..1_024).fold(OrdMap::new(), |m, i| m.insert_owned(Counted(i), Counted(i)));
        let before = entries(&base);
        // Each path node holds a key and a value.
        let bound = 4 * usize::from(base.root.as_ref().unwrap().height);

        let (inserted, c1) =
            clones_during(|| base.clone().insert_owned(Counted(5_000), Counted(1)));
        let (adjusted, c2) = clones_during(|| base.clone().adjust(&Counted(700), |_| Counted(0)));
        let ((removed_map, removed), c3) =
            clones_during(|| base.clone().remove_owned(&Counted(512)));
        for c in [c1, c2, c3] {
            assert!(c > 0 && c <= bound, "{c} clones, bound {bound}");
        }

        assert_eq!(
            entries(&base),
            before,
            "the retained snapshot never changes"
        );
        assert_eq!(inserted.get(&Counted(5_000)), Some(&Counted(1)));
        assert_eq!(adjusted.get(&Counted(700)), Some(&Counted(0)));
        assert_eq!(removed, Some(Counted(512)));
        assert_eq!(removed_map.get(&Counted(512)), None);
        for map in [&inserted, &adjusted, &removed_map, &base] {
            check_avl(map.root.as_ref());
        }
    }

    #[test]
    fn borrowing_remove_of_an_absent_key_shares_the_map() {
        let base = (0..256).fold(OrdMap::new(), |m, i| m.insert_owned(Counted(i), Counted(i)));
        let (same, clones) = clones_during(|| base.remove(&Counted(10_000)));
        assert_eq!(clones, 0, "an absent key copies no path");
        assert!(Arc::ptr_eq(
            same.root.as_ref().unwrap(),
            base.root.as_ref().unwrap()
        ));
    }

    /// Mixed consuming edits with randomly retained snapshots, against a
    /// `BTreeMap` model captured at each snapshot.
    #[test]
    fn retained_snapshots_survive_consuming_edits() {
        use std::collections::BTreeMap;

        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        let mut next = move |n: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            u32::try_from(state % n).unwrap()
        };
        let mut map: OrdMap<u32, u32> = OrdMap::new();
        let mut model: BTreeMap<u32, u32> = BTreeMap::new();
        let mut snapshots: Vec<(OrdMap<u32, u32>, BTreeMap<u32, u32>)> = Vec::new();
        for step in 0..8_000_u32 {
            let key = next(512);
            match next(5) {
                0 | 1 => {
                    map = map.insert_owned(key, step);
                    model.insert(key, step);
                }
                2 => {
                    let (next_map, removed) = map.remove_owned(&key);
                    map = next_map;
                    assert_eq!(removed, model.remove(&key));
                }
                3 => {
                    map = map.adjust(&key, |v| v ^ 0xFFFF);
                    if let Some(v) = model.get_mut(&key) {
                        *v ^= 0xFFFF;
                    }
                }
                _ => {
                    // Borrowing operations interleave with consuming ones.
                    map = if step % 2 == 0 {
                        model.insert(key, step);
                        map.insert(key, step)
                    } else {
                        model.remove(&key);
                        map.remove(&key)
                    };
                }
            }
            if next(40) == 0 {
                snapshots.push((map.clone(), model.clone()));
            }
            if next(90) == 0 && !snapshots.is_empty() {
                let i = usize::try_from(next(snapshots.len() as u64)).unwrap();
                snapshots.swap_remove(i);
            }
        }
        for (snapshot, expected) in snapshots.iter().chain(core::iter::once(&(map, model))) {
            check_avl(snapshot.root.as_ref());
            assert_eq!(snapshot.len(), expected.len());
            assert!(
                snapshot
                    .iter()
                    .map(|(k, v)| (*k, *v))
                    .eq(expected.iter().map(|(k, v)| (*k, *v)))
            );
        }
    }

    #[test]
    fn test_basic_operations() {
        let map = OrdMap::new().insert("b", 2).insert("a", 1).insert("c", 3);

        assert_eq!(map.len(), 3);
        assert_eq!(map.get(&"a"), Some(&1));
        assert_eq!(map.get(&"b"), Some(&2));
        assert_eq!(map.get(&"c"), Some(&3));
        assert_eq!(map.get(&"d"), None);
    }

    #[test]
    fn test_update() {
        let map = OrdMap::new().insert("a", 1);
        let map = map.insert("a", 10);

        assert_eq!(map.len(), 1);
        assert_eq!(map.get(&"a"), Some(&10));
    }

    #[test]
    fn test_from_iter_duplicate_keys_last_wins() {
        let map: OrdMap<i32, i32> = [(1, 10), (2, 20), (1, 99)].into_iter().collect();

        assert_eq!(map.len(), 2);
        assert_eq!(map.get(&1), Some(&99));
        assert_eq!(map.get(&2), Some(&20));
    }

    #[test]
    fn test_structor_builds() {
        let mut s = OrdMap::structor();
        s.insert(2, "b");
        s.insert(1, "a");
        s.insert(3, "c");

        let map = s.finish();

        let keys: Vec<_> = map.keys().copied().collect();
        assert_eq!(keys, vec![1, 2, 3]);
    }

    #[test]
    fn test_structor_duplicate_keys_last_wins() {
        let mut s = OrdMap::structor();
        s.insert(1, "first");
        s.insert(2, "only");
        s.insert(1, "second");
        s.insert(1, "last");

        let map = s.finish();

        assert_eq!(map.len(), 2);
        assert_eq!(map.get(&1), Some(&"last"));
        assert_eq!(map.get(&2), Some(&"only"));
    }

    #[test]
    fn test_remove() {
        let map = OrdMap::new().insert("a", 1).insert("b", 2).insert("c", 3);

        let map = map.remove(&"b");
        assert_eq!(map.len(), 2);
        assert_eq!(map.get(&"b"), None);
    }

    #[test]
    fn test_iteration() {
        let map = OrdMap::new().insert(3, "c").insert(1, "a").insert(2, "b");

        let keys: Vec<_> = map.keys().copied().collect();
        assert_eq!(keys, vec![1, 2, 3]);
    }

    #[test]
    fn test_min_max() {
        let map = OrdMap::new().insert(3, "c").insert(1, "a").insert(2, "b");

        assert_eq!(map.min(), Some((&1, &"a")));
        assert_eq!(map.max(), Some((&3, &"c")));
    }
}

#[cfg(all(test, feature = "serde"))]
mod serde_tests {
    use super::*;

    #[test]
    fn serde_roundtrip_map() {
        let m = (0..1000).fold(OrdMap::new(), |m, i| m.insert(i, i * 2));
        let json = serde_json::to_string(&m).unwrap();
        let back: OrdMap<i32, i32> = serde_json::from_str(&json).unwrap();
        assert_eq!(m, back);
    }

    /// S1 regression: attacker-shaped input can no longer dictate tree
    /// structure (depth/height/ordering) — only entries.
    #[test]
    fn serde_input_cannot_forge_structure() {
        let back: OrdMap<i32, i32> = serde_json::from_str("[[3,30],[1,10],[2,20]]").unwrap();
        assert_eq!(back.get(&1), Some(&10));
        assert_eq!(back.get(&2), Some(&20));
        assert_eq!(back.get(&3), Some(&30));
    }

    /// S1 regression: a large input must deserialize without overflowing the
    /// stack (rebuilt via `insert`, one AVL rotation at a time).
    #[test]
    fn serde_deep_input_no_overflow() {
        let json =
            serde_json::to_string(&(0..100_000u32).map(|i| (i, i)).collect::<Vec<_>>()).unwrap();
        let m: OrdMap<u32, u32> = serde_json::from_str(&json).unwrap();
        assert_eq!(m.len(), 100_000);
    }
}
