//! Maps and sets with a quick hash. The one of the standard library guards against keys chosen to
//! collide, which here could only slow the page that chose them.

use brio::atoms::Quick;
use std::hash::BuildHasherDefault;

pub type HashMap<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<Quick>>;
pub type HashSet<K> = std::collections::HashSet<K, BuildHasherDefault<Quick>>;
