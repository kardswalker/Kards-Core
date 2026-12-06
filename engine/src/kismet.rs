//! Interpreter for *exported* cooked Kismet bytecode (CUE4Parse JSON).
//!
//! This is the host-bridge core: it executes the original blueprint functions
//! unchanged. Everything that is not bytecode (engine libraries, C++ methods of
//! `BaseCardObject`, UI notifiers) is reached through the [`Host`] trait, and
//! the host must either implement a call exactly or refuse it. Unknown
//! instructions, unknown calls and uninitialised variables are errors; nothing
//! is silently skipped.
use serde_json::Value as Json;
use std::collections::{BTreeMap, HashMap};

pub type Res<T> = Result<T, String>;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Array(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Struct(BTreeMap<String, Value>),
    Obj(usize),
}

impl Value {
    fn truthy(&self) -> Res<bool> {
        match self {
            Value::Bool(b) => Ok(*b),
            other => Err(format!("expected bool, got {other:?}")),
        }
    }
    fn int(&self) -> Res<i64> {
        match self {
            Value::Int(v) => Ok(*v),
            Value::Bool(b) => Ok(*b as i64),
            other => Err(format!("expected int, got {other:?}")),
        }
    }
    fn num(&self) -> Res<f64> {
        match self {
            Value::Int(v) => Ok(*v as f64),
            Value::Float(v) => Ok(*v),
            other => Err(format!("expected number, got {other:?}")),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Object {
    pub class: String,
    /// Instance variables (`EX_InstanceVariable`).
    pub vars: HashMap<String, Value>,
    /// Persistent ubergraph frame (`EX_LetValueOnPersistentFrame`).
    pub frame: HashMap<String, Value>,
}

impl Object {
    /// Instance variables are keyed case-insensitively, like Unreal names.
    pub fn set(&mut self, name: &str, v: Value) {
        self.vars.insert(name.to_ascii_lowercase(), v);
    }
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.vars.get(&name.to_ascii_lowercase())
    }
}

struct Param {
    name: String,
    out: bool,
    ret: bool,
    param: bool,
}

struct Func {
    params: Vec<Param>,
    locals: Vec<(String, Value)>,
    local_structs: Vec<(String, String)>,
    code: Vec<Json>,
    offsets: HashMap<i64, usize>,
}

#[derive(Default)]
pub struct Program {
    funcs: HashMap<String, HashMap<String, Func>>,
    parents: HashMap<String, String>,
    /// Declared instance variables with their type defaults.
    declared: HashMap<String, Vec<(String, Value)>>,
    /// Class default object properties (`Default__<Class>`).
    defaults: HashMap<String, Vec<(String, Value)>>,
    /// Card event hooks that no override declares an output for. An unresolved
    /// call to one of these is the C++ base implementation, which does nothing.
    void_hooks: std::collections::HashSet<String>,
    /// Field layouts of native/user structs, so a struct variable starts with
    /// its members at their type defaults (`register_struct`).
    structs: HashMap<String, Vec<(String, Value)>>,
    enum_labels: HashMap<String, BTreeMap<i64, String>>,
}

/// CDO JSON -> Value. Numbers keep integer-ness; objects become structs.
fn from_json(v: &Json) -> Value {
    match v {
        Json::Null => Value::Null,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => n
            .as_i64()
            .map(Value::Int)
            .unwrap_or_else(|| Value::Float(n.as_f64().unwrap_or(0.0))),
        Json::String(t) => Value::Str(t.clone()),
        Json::Array(a) => Value::Array(a.iter().map(from_json).collect()),
        Json::Object(o) => {
            Value::Struct(o.iter().map(|(k, v)| (k.clone(), from_json(v))).collect())
        }
    }
}

fn flags(p: &Json) -> Vec<&str> {
    p.get("PropertyFlags")
        .and_then(Json::as_str)
        .unwrap_or("")
        .split('|')
        .map(str::trim)
        .collect()
}

fn default_for(p: &Json) -> Value {
    match p.get("Type").and_then(Json::as_str).unwrap_or("") {
        "BoolProperty" => Value::Bool(false),
        "ArrayProperty" | "SetProperty" => Value::Array(vec![]),
        "MapProperty" => Value::Map(vec![]),
        "StructProperty" => Value::Struct(BTreeMap::new()),
        "ObjectProperty" | "ClassProperty" | "InterfaceProperty" | "SoftObjectProperty" => {
            Value::Null
        }
        "StrProperty" | "NameProperty" | "TextProperty" => Value::Str(String::new()),
        "FloatProperty" | "DoubleProperty" => Value::Float(0.0),
        _ => Value::Int(0),
    }
}

/// `BlueprintGeneratedClass'BP_Logic_C'` -> `BP_Logic_C`
fn short(name: &str) -> String {
    name.rsplit('\'').nth(1).unwrap_or(name).to_string()
}

impl Program {
    pub fn has_class(&self, name: &str) -> bool {
        self.declared.contains_key(name)
    }

    /// Registered-event indices from the UE4SS ERegisteredCardFunction enum.
    /// Only actual bytecode overrides participate; inherited overrides count.
    pub fn card_triggers(&self, class: &str) -> Vec<Value> {
        let names: Vec<String> =
            serde_json::from_str(include_str!("../data/registered_card_functions.json"))
                .expect("registered card enum");
        names
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, name)| self.find(class, name).is_some())
            .map(|(i, _)| Value::Int(i as i64))
            .collect()
    }
    /// Load one exported asset (a JSON array of exports).
    pub fn load(&mut self, text: &str) -> Res<()> {
        let exports: Vec<Json> =
            serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
        for e in &exports {
            match e.get("Type").and_then(Json::as_str) {
                Some("UserDefinedEnum") => {
                    let mut labels = BTreeMap::new();
                    if let Some(names) = e.get("Names").and_then(Json::as_object) {
                        for (name, value) in names {
                            let value = value.as_i64().ok_or("invalid enum ordinal")?;
                            let short = name.rsplit("::").next().unwrap_or(name);
                            let label = e
                                .pointer("/Properties/DisplayNameMap")
                                .and_then(Json::as_array)
                                .into_iter()
                                .flatten()
                                .find(|row| row["Key"].as_str() == Some(short))
                                .and_then(|row| {
                                    row.pointer("/Value/CultureInvariantString")
                                        .or_else(|| row.pointer("/Value/SourceString"))
                                })
                                .and_then(Json::as_str)
                                .unwrap_or(short);
                            labels.insert(value, label.to_string());
                        }
                    }
                    self.enum_labels.insert(
                        e["Name"]
                            .as_str()
                            .ok_or("unnamed enum")?
                            .to_ascii_lowercase(),
                        labels,
                    );
                }
                Some("BlueprintGeneratedClass") => {
                    let name = e["Name"].as_str().unwrap_or("").to_string();
                    let vars = e
                        .get("ChildProperties")
                        .and_then(Json::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|p| {
                            Some((
                                p.get("Name")?.as_str()?.to_ascii_lowercase(),
                                default_for(p),
                            ))
                        })
                        .collect();
                    self.declared.insert(name.clone(), vars);
                    if let Some(sup) = e.pointer("/SuperStruct/ObjectName").and_then(Json::as_str) {
                        self.parents.insert(name, short(sup));
                    }
                }
                Some(_)
                    if e["Name"]
                        .as_str()
                        .is_some_and(|n| n.starts_with("Default__")) =>
                {
                    let class = e["Name"].as_str().unwrap_or("")["Default__".len()..].to_string();
                    let props = e
                        .get("Properties")
                        .and_then(Json::as_object)
                        .into_iter()
                        .flatten()
                        .map(|(k, v)| (k.to_ascii_lowercase(), from_json(v)))
                        .collect();
                    self.defaults.insert(class, props);
                }
                Some("Function") => {
                    let Some(code) = e.get("ScriptBytecode").and_then(Json::as_array) else {
                        continue;
                    };
                    let class = short(
                        e.pointer("/Outer/ObjectName")
                            .and_then(Json::as_str)
                            .unwrap_or(""),
                    );
                    let mut params = vec![];
                    let mut locals = vec![];
                    let mut local_structs = vec![];
                    for p in e
                        .get("ChildProperties")
                        .and_then(Json::as_array)
                        .into_iter()
                        .flatten()
                    {
                        let f = flags(p);
                        let name = p["Name"].as_str().unwrap_or("").to_ascii_lowercase();
                        params.push(Param {
                            name: name.clone(),
                            out: f.contains(&"OutParm"),
                            ret: f.contains(&"ReturnParm"),
                            param: f.contains(&"Parm"),
                        });
                        if let Some(st) = p.pointer("/Struct/ObjectName").and_then(Json::as_str) {
                            local_structs.push((name.clone(), short(st)));
                        }
                        locals.push((name, default_for(p)));
                    }
                    let offsets = code
                        .iter()
                        .enumerate()
                        .filter_map(|(i, n)| n["StatementIndex"].as_i64().map(|o| (o, i)))
                        .collect();
                    let name = e["Name"].as_str().unwrap_or("").to_string();
                    self.funcs.entry(class).or_default().insert(
                        name.to_ascii_lowercase(),
                        Func {
                            params,
                            locals,
                            local_structs,
                            code: code.clone(),
                            offsets,
                        },
                    );
                }
                _ => {}
            }
        }
        Ok(())
    }
    /// Register the card-event hooks whose every override is output-free
    /// (`data/card_hooks.json`, generated from the exported card classes).
    pub fn register_struct(&mut self, name: &str, fields: Vec<(&str, Value)>) {
        self.structs.insert(
            name.into(),
            fields
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        );
    }
    fn struct_default(&self, name: &str) -> Option<Value> {
        self.structs
            .get(name)
            .map(|f| Value::Struct(f.iter().cloned().collect()))
    }
    pub fn load_card_hooks(&mut self) {
        let native: Vec<String> =
            serde_json::from_str(include_str!("../data/native_card_events.json"))
                .expect("native card events");
        let table: HashMap<String, Json> =
            serde_json::from_str(include_str!("../data/card_hooks.json")).expect("card_hooks.json");
        for (name, info) in table {
            if native.iter().any(|n| n.eq_ignore_ascii_case(&name))
                && info["void"] == Json::Bool(true)
                && info["consistent_params"] == Json::Bool(true)
            {
                self.void_hooks.insert(name.to_ascii_lowercase());
            }
        }
    }
    fn find(&self, class: &str, name: &str) -> Option<(&str, &Func)> {
        let mut c = class;
        loop {
            if let Some((k, m)) = self.funcs.get_key_value(c) {
                if let Some(f) = m.get(&name.to_ascii_lowercase()) {
                    return Some((k, f));
                }
            }
            c = self.parents.get(c)?;
        }
    }
}

/// Result of a native call: the return value plus replacement values for
/// arguments passed by reference (index into the call's parameter list).
#[derive(Default)]
pub struct NativeOut {
    pub ret: Option<Value>,
    pub writes: Vec<(usize, Value)>,
}

pub trait Host {
    /// Called after an object is created, with its class chain (leaf first), so
    /// the host can add the members its native parent class declares.
    fn on_spawn(&mut self, _chain: &[String], _object: &mut Object) {}
    /// Replace a bytecode function with a host implementation (a documented
    /// profile such as "no registered listeners"). Checked before bytecode.
    fn override_call(
        &mut self,
        _objects: &mut Vec<Object>,
        _recv: &Value,
        _name: &str,
        _args: &[Value],
    ) -> Res<Option<NativeOut>> {
        Ok(None)
    }
    /// Called for any function that is not bytecode. `recv` is the explicit
    /// context object, if any. Return `Ok(None)` for "not implemented"; the VM
    /// turns that into an error.
    fn native(
        &mut self,
        objects: &mut Vec<Object>,
        recv: &Value,
        name: &str,
        args: &[Value],
    ) -> Res<Option<NativeOut>>;
}

#[derive(Default, Debug)]
pub struct CallResult {
    pub ret: Option<Value>,
    pub outs: HashMap<String, Value>,
}

enum Flow {
    Next,
    Return(Option<Value>),
}

enum Place {
    Local(String),
    Frame(usize, String, String),
    Inst(usize, String),
    Member(Box<Place>, String),
}

pub struct Vm<H: Host> {
    pub program: Program,
    pub host: H,
    pub objects: Vec<Object>,
    pub fuel: u64,
    /// `FunctionLibrary::GetStaticCard`: one default instance per card name.
    static_cards: HashMap<String, usize>,
    default_objects: HashMap<String, usize>,
}

struct Ctx<'a> {
    this: usize,
    locals: &'a mut HashMap<String, Value>,
    depth: u32,
}

/// User-defined struct members are stored as `<name>_<index>_<32 hex GUID>`;
/// the bytecode refers to them by that full name. Use the bare name as the key.
fn member_name(raw: &str) -> String {
    let mut parts = raw.rsplitn(3, '_');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(guid), Some(idx), Some(base))
            if guid.len() == 32
                && guid.chars().all(|c| c.is_ascii_hexdigit())
                && idx.chars().all(|c| c.is_ascii_digit()) =>
        {
            base.to_string()
        }
        _ => raw.to_string(),
    }
}

/// Unreal names compare case-insensitively, so variable keys are lowercased.
fn var_name(n: &Json) -> Res<String> {
    let v = n.get("Variable").ok_or("variable without name")?;
    if let Some(name) = v.pointer("/Property/Name").and_then(Json::as_str) {
        return Ok(name.to_ascii_lowercase());
    }
    let path = v
        .get("Path")
        .and_then(Json::as_array)
        .ok_or("variable without name")?;
    Ok(path
        .iter()
        .filter_map(Json::as_str)
        .collect::<Vec<_>>()
        .join(".")
        .to_ascii_lowercase())
}

fn func_name(n: &Json) -> String {
    match n.get("Function") {
        Some(Json::String(s)) => s.clone(),
        Some(f) => f["ObjectName"]
            .as_str()
            .unwrap_or("")
            .rsplit(':')
            .next()
            .unwrap_or("")
            .trim_end_matches('\'')
            .to_string(),
        None => String::new(),
    }
}

fn frame_key(property: &Json, name: &str) -> Option<String> {
    let owner = short(property.pointer("/Owner/ObjectName")?.as_str()?);
    let (_, function) = owner.split_once(':')?;
    if !function
        .to_ascii_lowercase()
        .starts_with("executeubergraph_")
    {
        return None;
    }
    Some(format!(
        "{}.{}",
        owner.to_ascii_lowercase(),
        name.to_ascii_lowercase()
    ))
}

impl<H: Host> Vm<H> {
    pub fn new(program: Program, host: H) -> Self {
        Vm {
            program,
            host,
            objects: vec![],
            fuel: 0,
            static_cards: HashMap::new(),
            default_objects: HashMap::new(),
        }
    }
    /// Create an object whose instance variables start at the class defaults,
    /// parents first (declared type defaults, then the default object's values).
    pub fn spawn(&mut self, class: &str) -> usize {
        let mut chain = vec![];
        let mut c = class;
        loop {
            chain.push(c.to_string());
            match self.program.parents.get(c) {
                Some(p) => c = p,
                None => break,
            }
        }
        let mut vars = HashMap::new();
        for c in chain.iter().rev() {
            for (k, v) in self
                .program
                .declared
                .get(c)
                .into_iter()
                .flatten()
                .chain(self.program.defaults.get(c).into_iter().flatten())
            {
                vars.insert(k.clone(), v.clone());
            }
        }
        let mut object = Object {
            class: class.into(),
            vars,
            ..Default::default()
        };
        self.host.on_spawn(&chain, &mut object);
        self.objects.push(object);
        self.objects.len() - 1
    }
    fn class_known(&self, class: &str) -> bool {
        self.program.declared.contains_key(class)
    }
    pub fn call(&mut self, this: usize, name: &str, args: Vec<(String, Value)>) -> Res<CallResult> {
        self.fuel = 1_000_000;
        self.invoke(this, name, args, 0)
    }

    /// Invoke a method using bytecode parameter order, including native parent
    /// implementations when the card has no blueprint override.
    pub fn call_positional(&mut self, this: usize, name: &str, args: Vec<Value>) -> Res<NativeOut> {
        self.fuel = 1_000_000;
        let object = self.objects.get(this).ok_or("Invalid method receiver")?;
        if let Some((_, f)) = self.program.find(&object.class, name) {
            let params: Vec<_> = f
                .params
                .iter()
                .filter(|p| p.param && !p.ret)
                .map(|p| (p.name.clone(), p.out))
                .collect();
            if args.len() != params.len() {
                return Err(format!("{name}: signature mismatch"));
            }
            let bound = params
                .iter()
                .zip(args)
                .map(|((key, _), value)| (key.clone(), value))
                .collect();
            let result = self.invoke(this, name, bound, 0)?;
            let writes = params
                .iter()
                .enumerate()
                .filter_map(|(i, (key, out))| {
                    if *out {
                        result.outs.get(key).cloned().map(|v| (i, v))
                    } else {
                        None
                    }
                })
                .collect();
            Ok(NativeOut {
                ret: result.ret,
                writes,
            })
        } else {
            self.native(&Value::Obj(this), name, &args)
        }
    }

    /// Roll back in-memory objects, persistent frames, static-card cache and host
    /// state on failure. Hosts used here must keep their effects in Clone state;
    /// this cannot undo external I/O. Program loading is deliberately excluded.
    pub fn transaction<T>(&mut self, action: impl FnOnce(&mut Self) -> Res<T>) -> Res<T>
    where
        H: Clone,
    {
        let objects = self.objects.clone();
        let host = self.host.clone();
        let static_cards = self.static_cards.clone();
        let default_objects = self.default_objects.clone();
        let fuel = self.fuel;
        match action(self) {
            Ok(result) => Ok(result),
            Err(error) => {
                self.objects = objects;
                self.host = host;
                self.static_cards = static_cards;
                self.default_objects = default_objects;
                self.fuel = fuel;
                Err(error)
            }
        }
    }

    fn invoke(
        &mut self,
        this: usize,
        name: &str,
        args: Vec<(String, Value)>,
        depth: u32,
    ) -> Res<CallResult> {
        if depth > 48 {
            return Err("call depth exceeded".into());
        }
        let class = self.objects[this].class.clone();
        let (_, f) = self
            .program
            .find(&class, name)
            .ok_or_else(|| format!("unresolved blueprint call {class}.{name}"))?;
        let mut locals: HashMap<String, Value> = f.locals.iter().cloned().collect();
        for (local, st) in &f.local_structs {
            if let Some(v) = self.program.struct_default(st) {
                locals.insert(local.clone(), v);
            }
        }
        let code = f.code.clone();
        let offsets = f.offsets.clone();
        let outs: Vec<(String, bool)> = f
            .params
            .iter()
            .filter(|p| p.out && p.param)
            .map(|p| (p.name.clone(), p.ret))
            .collect();
        let mut supplied = std::collections::HashSet::new();
        for (k, v) in args {
            let key = k.to_ascii_lowercase();
            if !f.params.iter().any(|p| p.param && !p.ret && p.name == key) {
                return Err(format!("{class}.{name}: unknown parameter {k}"));
            }
            if !supplied.insert(key.clone()) {
                return Err(format!("{class}.{name}: duplicate parameter {k}"));
            }
            locals.insert(key, v);
        }
        let ret = self
            .run(this, &mut locals, &code, &offsets, depth)
            .map_err(|e| format!("{class}.{name}: {e}"))?;
        let outs = outs
            .into_iter()
            .filter_map(|(n, _)| locals.get(&n).map(|v| (n, v.clone())))
            .collect();
        Ok(CallResult { ret, outs })
    }

    fn run(
        &mut self,
        this: usize,
        locals: &mut HashMap<String, Value>,
        code: &[Json],
        offsets: &HashMap<i64, usize>,
        depth: u32,
    ) -> Res<Option<Value>> {
        let jump = |o: i64| {
            offsets
                .get(&o)
                .copied()
                .ok_or_else(|| format!("invalid jump {o}"))
        };
        let mut stack: Vec<i64> = vec![];
        let mut i = 0;
        while i < code.len() {
            self.fuel = self
                .fuel
                .checked_sub(1)
                .ok_or("instruction budget exceeded")?;
            let n = &code[i];
            i += 1;
            let at = n["StatementIndex"].as_i64().unwrap_or(-1);
            let op = n["Inst"].as_str().unwrap_or("");
            let mut cx = Ctx {
                this,
                locals,
                depth,
            };
            let step: Res<Flow> = (|| {
                match op {
                    "EX_PushExecutionFlow" => {
                        stack.push(n["PushingAddress"].as_i64().ok_or("no push address")?)
                    }
                    "EX_PopExecutionFlow" => i = jump(stack.pop().ok_or("empty flow stack")?)?,
                    "EX_PopExecutionFlowIfNot" => {
                        if !self
                            .eval(&n["BooleanExpression"], &mut cx, None)?
                            .truthy()?
                        {
                            i = jump(stack.pop().ok_or("empty flow stack")?)?;
                        }
                    }
                    "EX_Jump" => i = jump(n["CodeOffset"].as_i64().ok_or("no offset")?)?,
                    "EX_ComputedJump" => {
                        i = jump(self.eval(&n["OffsetExpression"], &mut cx, None)?.int()?)?
                    }
                    "EX_JumpIfNot" => {
                        if !self
                            .eval(&n["BooleanExpression"], &mut cx, None)?
                            .truthy()?
                        {
                            i = jump(n["CodeOffset"].as_i64().ok_or("no offset")?)?;
                        }
                    }
                    "EX_Let" | "EX_LetBool" | "EX_LetObj" | "EX_LetWeakObjPtr" => {
                        let v = self.eval(&n["Expression"], &mut cx, None)?;
                        let p = self.place(&n["Variable"], &mut cx, None)?;
                        self.store(&p, v, &mut cx)?;
                    }
                    "EX_LetValueOnPersistentFrame" => {
                        let name = n
                            .pointer("/DestinationProperty/Property/Name")
                            .and_then(Json::as_str)
                            .ok_or("no frame slot")?;
                        let v = self.eval(&n["AssignmentExpression"], &mut cx, None)?;
                        let key = frame_key(&n["DestinationProperty"], name)
                            .ok_or("persistent frame slot has no ubergraph owner")?;
                        self.objects[this].frame.insert(key, v);
                    }
                    "EX_Return" => {
                        let v = self.eval(&n["Expression"], &mut cx, None)?;
                        return Ok(Flow::Return(if v == Value::Null { None } else { Some(v) }));
                    }
                    "EX_EndOfScript" => return Ok(Flow::Return(None)),
                    _ => {
                        self.eval(n, &mut cx, None)?;
                    }
                }
                Ok(Flow::Next)
            })();
            match step.map_err(|e| format!("@{at}: {e}"))? {
                Flow::Next => {}
                Flow::Return(v) => return Ok(v),
            }
        }
        Err("fell off bytecode".into())
    }

    fn place(&mut self, n: &Json, cx: &mut Ctx, recv: Option<usize>) -> Res<Place> {
        match n["Inst"].as_str().unwrap_or("") {
            "EX_LocalVariable" | "EX_LocalOutVariable" => {
                let name = var_name(n)?;
                let property = &n["Variable"];
                let parameter = property
                    .pointer("/Property/PropertyFlags")
                    .and_then(Json::as_str)
                    .is_some_and(|s| s.split('|').any(|f| f.trim() == "Parm"));
                match frame_key(property, &name).filter(|_| !parameter) {
                    Some(key) => Ok(Place::Frame(cx.this, key, name)),
                    None => Ok(Place::Local(name)),
                }
            }
            "EX_InstanceVariable" | "EX_DefaultVariable" => {
                Ok(Place::Inst(recv.unwrap_or(cx.this), var_name(n)?))
            }
            "EX_StructMemberContext" => {
                let base = self.place(&n["StructExpression"], cx, recv)?;
                let field = n
                    .pointer("/Property/Path/0")
                    .or_else(|| n.pointer("/Property/Property/Name"))
                    .and_then(Json::as_str)
                    .ok_or("no struct field")?;
                Ok(Place::Member(Box::new(base), member_name(field)))
            }
            "EX_Context" => {
                let obj = self.eval(&n["ObjectExpression"], cx, None)?;
                let Value::Obj(o) = obj else {
                    return Err("null context".into());
                };
                self.place(&n["ContextExpression"], cx, Some(o))
            }
            other => Err(format!("not an assignable expression: {other}")),
        }
    }
    fn load(&self, p: &Place, cx: &Ctx) -> Res<Value> {
        match p {
            Place::Local(k) => cx
                .locals
                .get(k)
                .cloned()
                .ok_or_else(|| format!("uninitialised local {k}")),
            Place::Frame(o, key, local) => self.objects[*o]
                .frame
                .get(key)
                .or_else(|| cx.locals.get(local))
                .cloned()
                .ok_or_else(|| format!("uninitialised frame slot {key}")),
            Place::Inst(o, k) => self.objects[*o]
                .vars
                .get(k)
                .cloned()
                .ok_or_else(|| format!("uninitialised instance variable {k}")),
            Place::Member(b, f) => match self.load(b, cx)? {
                Value::Struct(m) => m
                    .iter()
                    .find(|(k, _)| member_name(k).eq_ignore_ascii_case(f))
                    .map(|(_, v)| v.clone())
                    .ok_or_else(|| format!("uninitialised struct member {f}")),
                other => Err(format!("member {f} of non-struct {other:?}")),
            },
        }
    }
    fn store(&mut self, p: &Place, v: Value, cx: &mut Ctx) -> Res<()> {
        match p {
            Place::Local(k) => {
                cx.locals.insert(k.clone(), v);
            }
            Place::Frame(o, key, _) => {
                self.objects[*o].frame.insert(key.clone(), v);
            }
            Place::Inst(o, k) => {
                self.objects[*o].vars.insert(k.clone(), v);
            }
            Place::Member(b, f) => {
                let mut s = match self.load(b, cx)? {
                    Value::Struct(m) => m,
                    other => return Err(format!("member {f} of non-struct {other:?}")),
                };
                let key = s
                    .keys()
                    .find(|k| member_name(k).eq_ignore_ascii_case(f))
                    .cloned()
                    .ok_or_else(|| format!("uninitialised struct member {f}"))?;
                s.insert(key, v);
                self.store(b, Value::Struct(s), cx)?;
            }
        }
        Ok(())
    }

    fn eval(&mut self, n: &Json, cx: &mut Ctx, recv: Option<usize>) -> Res<Value> {
        self.fuel = self
            .fuel
            .checked_sub(1)
            .ok_or("expression budget exceeded")?;
        let op = n["Inst"].as_str().ok_or("node without instruction")?;
        Ok(match op {
            "EX_LocalVariable"
            | "EX_LocalOutVariable"
            | "EX_InstanceVariable"
            | "EX_DefaultVariable"
            | "EX_StructMemberContext" => {
                let p = self.place(n, cx, recv)?;
                self.load(&p, cx)?
            }
            "EX_Context" | "EX_InterfaceContext" | "EX_ClassContext" => {
                let key = if op == "EX_InterfaceContext" {
                    "InterfaceValue"
                } else {
                    "ObjectExpression"
                };
                let obj = self.eval(&n[key], cx, None)?;
                if op == "EX_InterfaceContext" {
                    return Ok(obj);
                }
                match obj {
                    Value::Obj(o) => self.eval(&n["ContextExpression"], cx, Some(o))?,
                    Value::Str(_) | Value::Null => {
                        // Library/default objects and null receivers: the call is routed
                        // to the host with the receiver value; a null object is an error.
                        if obj == Value::Null {
                            return Err("null context".into());
                        }
                        self.call_expr(&n["ContextExpression"], cx, &obj)?
                    }
                    other => return Err(format!("invalid context object {other:?}")),
                }
            }
            "EX_Self" => Value::Obj(recv.unwrap_or(cx.this)),
            "EX_Nothing" | "EX_NoObject" => Value::Null,
            "EX_IntZero" => Value::Int(0),
            "EX_IntOne" => Value::Int(1),
            "EX_True" => Value::Bool(true),
            "EX_False" => Value::Bool(false),
            "EX_IntConst" | "EX_ByteConst" | "EX_Int64Const" | "EX_UInt64Const" => {
                Value::Int(n["Value"].as_i64().ok_or("bad integer constant")?)
            }
            "EX_FloatConst" | "EX_DoubleConst" => {
                Value::Float(n["Value"].as_f64().ok_or("bad float constant")?)
            }
            "EX_StringConst" | "EX_UnicodeStringConst" | "EX_NameConst" => {
                Value::Str(n["Value"].as_str().unwrap_or("").to_string())
            }
            "EX_TextConst" => Value::Str(
                n.pointer("/Value/SourceString")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_string(),
            ),
            "EX_ObjectConst" => {
                let name = short(
                    n.pointer("/Value/ObjectName")
                        .and_then(Json::as_str)
                        .unwrap_or(""),
                );
                if let Some(class) = name
                    .strip_prefix("Default__")
                    .filter(|class| self.program.has_class(class))
                {
                    Value::Obj(self.default_object(class)?)
                } else {
                    Value::Str(name)
                }
            }
            "EX_VectorConst" | "EX_RotationConst" => Value::Struct(
                n["Value"]
                    .as_object()
                    .ok_or("bad vector")?
                    .iter()
                    .map(|(k, v)| (k.clone(), Value::Float(v.as_f64().unwrap_or(0.0))))
                    .collect(),
            ),
            "EX_StructConst" => {
                let items = n["Properties"].as_array().ok_or("bad struct constant")?;
                let mut vals = vec![];
                for it in items {
                    vals.push(self.eval(it, cx, None)?);
                }
                let sname = short(
                    n.pointer("/Struct/ObjectName")
                        .and_then(Json::as_str)
                        .unwrap_or(""),
                );
                match (
                    sname.as_str(),
                    vals.as_slice(),
                    self.program.structs.get(&sname),
                ) {
                    ("GameplayTag", [tag], _) => {
                        Value::Struct(BTreeMap::from([("TagName".to_string(), tag.clone())]))
                    }
                    // A struct constant lists its members in declaration order.
                    (_, vs, Some(layout)) if vs.len() == layout.len() => Value::Struct(
                        layout
                            .iter()
                            .map(|(k, _)| k.clone())
                            .zip(vs.iter().cloned())
                            .collect(),
                    ),
                    _ => {
                        return Err(format!(
                            "unmapped struct layout {sname} ({} members)",
                            vals.len()
                        ))
                    }
                }
            }
            "EX_SetArray" | "EX_ArrayConst" | "EX_SetSet" => {
                let items = n
                    .get("Elements")
                    .or_else(|| n.get("Items"))
                    .and_then(Json::as_array)
                    .cloned()
                    .unwrap_or_default();
                let mut vals = vec![];
                for it in &items {
                    vals.push(self.eval(it, cx, None)?);
                }
                if op != "EX_ArrayConst" {
                    let key = if op == "EX_SetSet" {
                        "SetProperty"
                    } else {
                        "AssigningProperty"
                    };
                    let p = self.place(&n[key], cx, None)?;
                    self.store(&p, Value::Array(vals.clone()), cx)?;
                }
                Value::Array(vals)
            }
            "EX_SwitchValue" => {
                let idx = self.eval(&n["IndexTerm"], cx, None)?;
                for c in n["Cases"].as_array().ok_or("no switch cases")? {
                    if self.eval(&c["CaseIndexValueTerm"], cx, None)? == idx {
                        return self.eval(&c["CaseTerm"], cx, None);
                    }
                }
                self.eval(&n["DefaultTerm"], cx, None)?
            }
            "EX_Cast" => {
                let v = self.eval(&n["Target"], cx, None)?;
                match n["ConversionType"].as_str().unwrap_or("") {
                    "CST_ObjectToBool" => Value::Bool(v != Value::Null),
                    "CST_InterfaceToBool" => Value::Bool(v != Value::Null),
                    "CST_ObjectToInterface" | "CST_InterfaceToObject" => v,
                    other => return Err(format!("unsupported conversion {other}")),
                }
            }
            "EX_DynamicCast" | "EX_ObjToInterfaceCast" | "EX_MetaCast" => {
                let v = self.eval(&n["Target"], cx, None)?;
                let class = short(
                    n.pointer("/InterfaceClass/ObjectName")
                        .or_else(|| n.pointer("/ClassPtr/ObjectName"))
                        .and_then(Json::as_str)
                        .unwrap_or(""),
                );
                match v {
                    Value::Obj(o) if self.is_a(&self.objects[o].class, &class) => Value::Obj(o),
                    _ => Value::Null,
                }
            }
            // A multicast delegate broadcast reaches whoever bound to it. Binding is done by UI
            // blueprints (EX_BindDelegate / EX_AddMulticastDelegate stay unmapped), so in a run
            // without UI there are no listeners and the broadcast does nothing.
            "EX_CallMulticastDelegate" => {
                for p in n
                    .get("Parameters")
                    .and_then(Json::as_array)
                    .cloned()
                    .unwrap_or_default()
                {
                    self.eval(&p, cx, None)?;
                }
                Value::Null
            }
            "EX_CallMath"
            | "EX_FinalFunction"
            | "EX_LocalFinalFunction"
            | "EX_LocalVirtualFunction"
            | "EX_VirtualFunction" => {
                let target = recv.map(Value::Obj).unwrap_or(Value::Null);
                self.call_expr(n, cx, &target)?
            }
            other => return Err(format!("unmapped opcode {other}")),
        })
    }

    fn is_a(&self, class: &str, want: &str) -> bool {
        let mut c = class;
        loop {
            if c == want {
                return true;
            }
            match self.program.parents.get(c) {
                Some(p) => c = p,
                None => return false,
            }
        }
    }

    pub fn default_object(&mut self, class: &str) -> Res<usize> {
        if !self.program.has_class(class) {
            return Err(format!("Unloaded default class {class}"));
        }
        if let Some(o) = self.default_objects.get(class) {
            return Ok(*o);
        }
        let o = self.spawn(class);
        self.default_objects.insert(class.into(), o);
        Ok(o)
    }

    /// Evaluate a call node. `target` is the explicit receiver (Null = `self`).
    fn call_expr(&mut self, n: &Json, cx: &mut Ctx, target: &Value) -> Res<Value> {
        let op = n["Inst"].as_str().unwrap_or("");
        if !matches!(
            op,
            "EX_CallMath"
                | "EX_FinalFunction"
                | "EX_LocalFinalFunction"
                | "EX_LocalVirtualFunction"
                | "EX_VirtualFunction"
        ) {
            // A context expression that is not a call (e.g. a property read).
            let o = if let Value::Obj(o) = target {
                Some(*o)
            } else {
                None
            };
            return self.eval(n, cx, o);
        }
        let name = func_name(n);
        let params = n
            .get("Parameters")
            .and_then(Json::as_array)
            .cloned()
            .unwrap_or_default();
        // Arguments are evaluated in the caller's context, not the receiver's.
        let mut args = vec![];
        for p in &params {
            args.push(self.eval(p, cx, None)?);
        }
        let this = match target {
            Value::Obj(o) => *o,
            _ => cx.this,
        };
        if op != "EX_CallMath" {
            if let Some(res) = self
                .host
                .override_call(&mut self.objects, target, &name, &args)?
            {
                for (i, v) in res.writes {
                    let pl = self.place(
                        params.get(i).ok_or("override wrote a missing argument")?,
                        cx,
                        None,
                    )?;
                    self.store(&pl, v, cx)?;
                }
                return Ok(res.ret.unwrap_or(Value::Null));
            }
        }
        if op != "EX_CallMath" && matches!(target, Value::Obj(_) | Value::Null) {
            let class = self.objects[this].class.clone();
            if let Some((_, f)) = self.program.find(&class, &name) {
                let bound: Vec<(String, bool)> = f
                    .params
                    .iter()
                    .filter(|p| p.param && !p.ret)
                    .map(|p| (p.name.clone(), p.out))
                    .collect();
                if bound.len() != params.len() {
                    return Err(format!(
                        "signature mismatch calling {class}.{name}: {} != {}",
                        bound.len(),
                        params.len()
                    ));
                }
                let passed: Vec<(String, Value)> = bound
                    .iter()
                    .zip(args)
                    .map(|((k, _), v)| (k.clone(), v))
                    .collect();
                let res = self.invoke(this, &name, passed, cx.depth + 1)?;
                for ((k, out), p) in bound.iter().zip(&params) {
                    if *out {
                        if let Some(v) = res.outs.get(k) {
                            let pl = self.place(p, cx, None)?;
                            self.store(&pl, v.clone(), cx)?;
                        }
                    }
                }
                return Ok(res.ret.unwrap_or(Value::Null));
            }
        }
        // A call without an explicit receiver is made on `self`.
        let recv = if op != "EX_CallMath" && matches!(target, Value::Null) {
            Value::Obj(cx.this)
        } else {
            target.clone()
        };
        let res = self.native(&recv, &name, &args)?;
        for (i, v) in res.writes {
            let pl = self.place(
                params.get(i).ok_or("native wrote a missing argument")?,
                cx,
                None,
            )?;
            self.store(&pl, v, cx)?;
        }
        Ok(res.ret.unwrap_or(Value::Null))
    }

    /// Engine object-model calls that need the program's classes.
    fn object_model(&mut self, name: &str, args: &[Value]) -> Res<Option<NativeOut>> {
        let ret = |v: Value| {
            Ok(Some(NativeOut {
                ret: Some(v),
                writes: vec![],
            }))
        };
        let lname = name.to_ascii_lowercase();
        match (lname.as_str(), args) {
            ("getenumeratoruserfriendlyname", [Value::Str(name), Value::Int(value)]) => {
                match self.program.enum_labels.get(&name.to_ascii_lowercase()) {
                    Some(labels) => {
                        ret(Value::Str(labels.get(value).cloned().ok_or_else(|| {
                            format!("{name}: unknown enum value {value}")
                        })?))
                    }
                    None => Ok(None),
                }
            }
            ("getobjectclass", [Value::Obj(o)]) => ret(Value::Str(self.objects[*o].class.clone())),
            ("getobjectclass", [Value::Null]) => ret(Value::Null),
            // SpawnObject(Class, Outer): the outer does not matter to the rules.
            ("spawnobject", [Value::Str(class), _]) if self.class_known(class) => {
                let o = self.spawn(class);
                ret(Value::Obj(o))
            }
            ("spawnobject", [Value::Null, _]) => ret(Value::Null),
            // The static card is the default instance of the card's class `<name>_C`.
            ("getstaticcard", [Value::Str(card)]) => {
                if let Some(o) = self.static_cards.get(card) {
                    return ret(Value::Obj(*o));
                }
                let class = format!("{card}_C");
                if !self.class_known(&class) {
                    return ret(Value::Null);
                }
                let o = self.spawn(&class);
                let triggers = self.program.card_triggers(&class);
                self.objects[o].set("usedTriggers", Value::Array(triggers));
                self.static_cards.insert(card.clone(), o);
                ret(Value::Obj(o))
            }
            // FunctionLibrary::GetStatic<Field>(cardName, out value): a read of the static card.
            (f, [Value::Str(card), _]) if f.starts_with("getstatic") && f != "getstaticcard" => {
                let member = match &f["getstatic".len()..] {
                    "type" => "Type",
                    "exilefaction" => "exileNation",
                    other if other.starts_with("has") => return self.static_flag(card, other),
                    other => other,
                };
                let card_obj =
                    match self.object_model("getstaticcard", &[Value::Str(card.clone())])? {
                        Some(NativeOut {
                            ret: Some(Value::Obj(o)),
                            ..
                        }) => o,
                        _ => return Err(format!("{f}: unknown card {card}")),
                    };
                let v = self.objects[card_obj]
                    .get(member)
                    .cloned()
                    .ok_or_else(|| format!("{f}: static card has no member {member}"))?;
                Ok(Some(NativeOut {
                    ret: None,
                    writes: vec![(1, v)],
                }))
            }
            _ => Ok(None),
        }
    }

    fn static_flag(&mut self, card: &str, field: &str) -> Res<Option<NativeOut>> {
        let o = match self.object_model("getstaticcard", &[Value::Str(card.into())])? {
            Some(NativeOut {
                ret: Some(Value::Obj(o)),
                ..
            }) => o,
            _ => return Err(format!("GetStatic{field}: unknown card {card}")),
        };
        let key = field.to_string();
        let v = self.objects[o]
            .get(&key)
            .cloned()
            .ok_or_else(|| format!("GetStatic{field}: no member {key}"))?;
        Ok(Some(NativeOut {
            ret: None,
            writes: vec![(1, v)],
        }))
    }

    fn native(&mut self, target: &Value, name: &str, args: &[Value]) -> Res<NativeOut> {
        if let Some(out) = self.object_model(name, args)? {
            return Ok(out);
        }
        if let Some(out) = crate::kismet_lib::call(name, args)? {
            return Ok(out);
        }
        if let Some(out) = crate::kismet_json::call(name, args)? {
            return Ok(out);
        }
        match self.host.native(&mut self.objects, target, name, args)? {
            Some(out) => Ok(out),
            None if self.program.void_hooks.contains(&name.to_ascii_lowercase())
                && matches!(target, Value::Obj(o) if self.is_a(&self.objects[*o].class, "BaseCardObject")) =>
            {
                Ok(NativeOut::default())
            }
            None => Err(format!("unmapped native call {name}")),
        }
    }
}
