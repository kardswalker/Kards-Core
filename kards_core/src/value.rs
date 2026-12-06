//! Value representation and the object arena.
//!
//! The Python host represents a blueprint object as a `KObj` with a `dict[str, Any]` of variables, and the interpreter
//! pays a string hash + PyObject boxing for every read and write. Here a value is a tagged enum and every object lives
//! in one flat `Vec`, addressed by an index: no reference counting, no per-node allocation, variable names interned to
//! `StrId` so a lookup is an integer probe.

use std::collections::HashMap;
use std::sync::Arc;

pub type StrId = u32;
pub type ObjId = u32;
pub type ListId = u32;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    None,
    Int(i32),
    Bool(bool),
    Float(f32),
    Str(StrId),
    Obj(ObjId),
    List(ListId),
}

impl Value {
    pub fn as_int(&self) -> i32 {
        match self {
            Value::Int(v) => *v,
            Value::Bool(v) => *v as i32,
            Value::Float(v) => *v as i32,
            _ => 0,
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            Value::Bool(v) => *v,
            Value::Int(v) => *v != 0,
            Value::None => false,
            Value::Obj(id) => *id != u32::MAX,
            Value::Str(_) | Value::Float(_) | Value::List(_) => true,
        }
    }

    pub fn is_none(&self) -> bool {
        matches!(self, Value::None)
    }
}

/// Interned strings: `StrId` compares and hashes as an integer.
#[derive(Default)]
pub struct Interner {
    map: HashMap<String, StrId>,
    names: Vec<String>,
}

impl Interner {
    pub fn intern(&mut self, text: &str) -> StrId {
        if let Some(id) = self.map.get(text) {
            return *id;
        }
        let id = self.names.len() as StrId;
        self.names.push(text.to_string());
        self.map.insert(text.to_string(), id);
        id
    }

    /// Case-insensitive lookup used by the blueprint's own variable reads (Unreal names ignore case).
    pub fn intern_ci(&mut self, text: &str) -> StrId {
        let lower = text.to_lowercase();
        self.intern(&lower)
    }

    pub fn get(&self, id: StrId) -> &str {
        self.names.get(id as usize).map(|s| s.as_str()).unwrap_or("")
    }
}

/// One blueprint object: a negative synthetic id (the host's static card templates), a card instance, or a singleton.
#[derive(Clone)]
pub struct Obj {
    pub class: StrId,
    pub vars: HashMap<StrId, Value>,
    /// The blueprint's persistent frame (`H.frame(self)` in the Python host, written as `P['name']`): event payloads
    /// such as `K2Node_Event_cardPlayed`, kept across calls on the same object.
    pub frame: HashMap<StrId, Value>,
}

impl Obj {
    pub fn new(class: StrId) -> Self {
        Obj { class, vars: HashMap::with_capacity(16), frame: HashMap::with_capacity(8) }
    }
}

/// Flat storage for objects and lists. Everything is addressed by index, so no borrow of the arena outlives a step.
#[derive(Clone, Default)]
pub struct Arena {
    /// Objects are shared across speculative VM forks and copied only on first write.
    /// A decision branch typically touches only a small fraction of the Blueprint object graph.
    pub objects: Vec<Arc<Obj>>,
    /// Container values are also shared across speculative branches and copied on first mutation.
    pub lists: Vec<Arc<Vec<Value>>>,
    /// One object per class: `EX_ObjectConst` hands out these singletons (`H.obj(...)` in the Python host).
    pub singletons: HashMap<StrId, ObjId>,
    /// Interned id of the `side` variable, so primitives can read it without the program's string table.
    pub side_field: Option<StrId>,
    /// Interned ids of the card variables primitives read by name (`defId`, `loc`).
    pub def_field: Option<StrId>,
    pub loc_field: Option<StrId>,
    /// Interned ids of the card variables a blueprint reads through `H.iv`.
    pub card_id_field: Option<StrId>,
    pub attack_field: Option<StrId>,
    pub defense_field: Option<StrId>,
    pub max_defense_field: Option<StrId>,
    pub name_field: Option<StrId>,
    pub range_field: Option<StrId>,
    /// engine card id -> its mirror object (the blueprint speaks in objects, the engine in ids)
    pub card_objs: HashMap<i32, ObjId>,
    /// The program's string table, so a mirror can intern a card name without the VM's help.
    ///
    /// Dynamic strings live here, starting at `0`; `Value::Str(id)` addresses them as
    /// `program.strings.len() + index` (see [`Arena::string_base`] and `prims::text_of`). The host installs an empty
    /// table for a run (`Arena::string_sink = Some(Vec::new())`); without a sink dynamic ids resolve to "".
    pub string_sink: Option<Vec<String>>,
    /// `program.strings.len()`: the offset of the dynamic string table inside the `Value::Str` id space.
    pub string_base: usize,
    /// Class id used for card mirrors.
    pub class_name: Option<StrId>,
}

impl Arena {
    pub fn alloc(&mut self, obj: Obj) -> ObjId {
        self.objects.push(Arc::new(obj));
        (self.objects.len() - 1) as ObjId
    }

    pub fn obj(&self, id: ObjId) -> Option<&Obj> {
        self.objects.get(id as usize).map(Arc::as_ref)
    }

    pub fn obj_mut(&mut self, id: ObjId) -> Option<&mut Obj> {
        self.objects.get_mut(id as usize).map(Arc::make_mut)
    }

    pub fn get_var(&self, id: ObjId, field: StrId) -> Value {
        self.obj(id)
            .and_then(|o| o.vars.get(&field).cloned())
            .unwrap_or(Value::None)
    }

    pub fn set_var(&mut self, id: ObjId, field: StrId, value: Value) {
        if let Some(o) = self.obj_mut(id) {
            o.vars.insert(field, value);
        }
    }

    pub fn get_frame(&self, id: ObjId, field: StrId) -> Value {
        self.obj(id)
            .and_then(|o| o.frame.get(&field).cloned())
            .unwrap_or(Value::None)
    }

    pub fn set_frame(&mut self, id: ObjId, field: StrId, value: Value) {
        if let Some(o) = self.obj_mut(id) {
            o.frame.insert(field, value);
        }
    }

    pub fn singleton(&mut self, class: StrId) -> ObjId {
        if let Some(id) = self.singletons.get(&class) {
            return *id;
        }
        let id = self.alloc(Obj::new(class));
        self.singletons.insert(class, id);
        id
    }

    /// The mirror object of an engine card, created once and then reused (the Python host's `mirror_of`).
    pub fn mirror_card(&mut self, card: &crate::state::CardState) -> ObjId {
        if let Some(id) = self.card_objs.get(&card.id) {
            return *id;
        }
        let class = self.class_name.unwrap_or(0);
        let mut obj = Obj::new(class);
        let mut set = |field: Option<StrId>, value: Value| {
            if let Some(f) = field {
                obj.vars.insert(f, value);
            }
        };
        set(self.card_id_field, Value::Int(card.id));
        set(self.attack_field, Value::Int(card.attack));
        set(self.defense_field, Value::Int(card.defense));
        set(self.max_defense_field, Value::Int(card.max_defense));
        set(self.range_field, Value::Int(card.range));
        set(self.loc_field, Value::Int(card.loc as i32));
        set(self.side_field, Value::Int(card.owner as i32));
        if let Some(f) = self.name_field {
            let text = card.def_id.clone();
            let base = self.string_base;
            let id = self.string_sink.as_mut().map(|table| {
                let index = match table.iter().position(|s| *s == text) {
                    Some(existing) => existing,
                    None => {
                        table.push(text.clone());
                        table.len() - 1
                    }
                };
                // `Value::Str` ids are program strings first, then the dynamic table
                base as StrId + index as StrId
            });
            if let Some(sid) = id {
                obj.vars.insert(f, Value::Str(sid));
            }
        }
        let id = self.alloc(obj);
        self.card_objs.insert(card.id, id);
        id
    }

    /// Write the engine card's numbers back into its mirror: the blueprint reads `attack`/`defense`/`location`/`side`
    /// from the object, so every state change has to be visible there.
    pub fn sync_card(&mut self, card: &crate::state::CardState) {
        let Some(id) = self.card_objs.get(&card.id).copied() else { return };
        for (field, value) in [
            (self.attack_field, Value::Int(card.attack)),
            (self.defense_field, Value::Int(card.defense)),
            (self.max_defense_field, Value::Int(card.max_defense)),
            (self.range_field, Value::Int(card.range)),
            (self.loc_field, Value::Int(card.loc as i32)),
            (self.side_field, Value::Int(card.owner as i32)),
        ] {
            if let Some(f) = field {
                if let Some(obj) = self.obj_mut(id) {
                    obj.vars.insert(f, value);
                }
            }
        }
    }

    pub fn alloc_list(&mut self, items: Vec<Value>) -> ListId {
        self.lists.push(Arc::new(items));
        (self.lists.len() - 1) as ListId
    }

    pub fn list(&self, id: ListId) -> &[Value] {
        self.lists.get(id as usize).map(|v| v.as_ref().as_slice()).unwrap_or(&[])
    }

    pub fn list_mut(&mut self, id: ListId) -> Option<&mut Vec<Value>> {
        self.lists.get_mut(id as usize).map(Arc::make_mut)
    }

    pub fn replace_list(&mut self, id: ListId, items: Vec<Value>) {
        if let Some(list) = self.lists.get_mut(id as usize) {
            *list = Arc::new(items);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloned_arena_shares_objects_until_a_branch_writes() {
        let mut original = Arena::default();
        let id = original.alloc(Obj::new(0));
        original.set_var(id, 7, Value::Int(1));
        let list_id = original.alloc_list(vec![Value::Int(4)]);

        let mut branch = original.clone();
        assert!(Arc::ptr_eq(&original.objects[id as usize], &branch.objects[id as usize]));
        assert!(Arc::ptr_eq(&original.lists[list_id as usize], &branch.lists[list_id as usize]));

        branch.set_var(id, 7, Value::Int(2));
        branch.list_mut(list_id).unwrap().push(Value::Int(5));
        assert_eq!(original.get_var(id, 7).as_int(), 1);
        assert_eq!(branch.get_var(id, 7).as_int(), 2);
        assert_eq!(original.list(list_id), &[Value::Int(4)]);
        assert_eq!(branch.list(list_id), &[Value::Int(4), Value::Int(5)]);
        assert!(!Arc::ptr_eq(&original.objects[id as usize], &branch.objects[id as usize]));
        assert!(!Arc::ptr_eq(&original.lists[list_id as usize], &branch.lists[list_id as usize]));
    }
}
