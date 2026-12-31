//! Immutable snapshots for append. A fold can keep extending one vector even
//! when its previous value is still in scope or stored in a record. Only the
//! latest prefix can extend in place. PF types are finite and nonrecursive, so
//! an element of [T] cannot itself contain the same [T] as a descendant.
use super::{Value, charge};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Debug)]
pub(super) struct Buffer {
    pending: Mutex<Vec<Value>>,
    // Giving out a borrowed slice permanently seals the vector. Indexing and
    // length queries do not seal it. Subsequent appends fork from the prefix.
    sealed: OnceLock<Vec<Value>>,
}

impl Value {
    pub(super) fn list(&self) -> Result<&[Value], String> {
        match self {
            Self::List(a) => Ok(a),
            Self::Prefix(buffer, n) => {
                let values = buffer
                    .sealed
                    .get_or_init(|| std::mem::take(&mut *buffer.pending.lock().unwrap()));
                Ok(&values[..*n])
            }
            _ => Err("expected an array or a tuple".into()),
        }
    }

    pub(super) fn array_len(&self) -> Result<usize, String> {
        match self {
            Self::Prefix(_, n) => Ok(*n),
            _ => Ok(self.list()?.len()),
        }
    }

    pub(super) fn item(&self, index: usize) -> Result<Value, String> {
        const MESSAGE: &str = "array index out of bounds";
        if let Self::Prefix(buffer, n) = self {
            if index >= *n {
                return Err(MESSAGE.into());
            }
            let pending = buffer.pending.lock().unwrap();
            if let Some(v) = pending.get(index) {
                return Ok(v.clone());
            }
        }
        self.list()?
            .get(index)
            .cloned()
            .ok_or_else(|| MESSAGE.into())
    }

    pub(super) fn append(&self, value: Value, bytes: &mut usize) -> Result<Value, String> {
        if let Self::Prefix(buffer, n) = self {
            let mut pending = buffer.pending.lock().unwrap();
            // Prefixes are nonempty. A sealed buffer has an empty pending vector.
            if pending.len() == *n {
                if pending.len() == pending.capacity() {
                    charge(bytes, pending.capacity() * size_of::<Value>())?;
                }
                pending.push(value);
                return Ok(Self::Prefix(buffer.clone(), n + 1));
            }
        }
        let xs = self.list()?;
        let len = xs.len() + 1;
        let cap = len.max(4);
        charge(bytes, cap * size_of::<Value>() + size_of::<Buffer>())?;
        let mut pending = Vec::with_capacity(cap);
        pending.extend_from_slice(xs);
        pending.push(value);
        let buffer = Buffer {
            pending: Mutex::new(pending),
            sealed: OnceLock::new(),
        };
        Ok(Self::Prefix(Arc::new(buffer), len))
    }
}
