//! Optional REPL metadata for ordinary mlua userdata. Binding and ownership stay
//! with mlua; this description is the discoverable public surface of a type.
use std::collections::HashSet;

use mlua::{Lua, Table, UserData, Value};

#[derive(Clone, Copy)]
pub enum MemberKind {
    Field,
    Method,
}

pub struct ObjectMember {
    pub name: &'static str,
    pub kind: MemberKind,
    pub args: &'static [&'static str],
    pub doc: &'static str,
}

impl ObjectMember {
    pub const fn field(name: &'static str, doc: &'static str) -> Self {
        Self {
            name,
            kind: MemberKind::Field,
            args: &[],
            doc,
        }
    }

    /// Arguments exclude the implicit receiver used by Lua's colon syntax.
    pub const fn method(
        name: &'static str,
        args: &'static [&'static str],
        doc: &'static str,
    ) -> Self {
        Self {
            name,
            kind: MemberKind::Method,
            args,
            doc,
        }
    }
}

pub struct ObjectType {
    pub name: &'static str,
    pub doc: &'static str,
    pub members: &'static [ObjectMember],
}

/// Opt in to member completion, help, and live inspection. Metadata is static:
/// completion/help never call the object's methods, field getters, or inspector.
/// Only listed members are advertised; mlua still determines what is callable.
pub trait ReplObject: UserData + 'static {
    const TYPE: ObjectType;

    /// A brief, cheap display used when an object is printed, including in tables.
    fn summary(&self) -> mlua::Result<String> {
        Ok(Self::TYPE.name.to_owned())
    }

    /// Build a fresh snapshot for `(i object)`. This can expose richer state than
    /// the public fields, without evaluating Lua getters or mutating the object.
    fn inspect(&self, lua: &Lua) -> mlua::Result<Value>;
}

impl ObjectType {
    pub(crate) fn table(&self, lua: &Lua) -> mlua::Result<Table> {
        if self.name.trim().is_empty() {
            return Err(mlua::Error::external("object type needs a name"));
        }
        let mut names = HashSet::new();
        for member in self.members {
            let mut chars = member.name.chars();
            let valid = chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
                && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '-');
            if !valid || !names.insert(member.name) {
                return Err(mlua::Error::external(format!(
                    "invalid or duplicate object member: {}",
                    member.name
                )));
            }
        }
        let spec = lua.create_table()?;
        spec.set("name", self.name)?;
        spec.set("doc", self.doc)?;
        let members = lua.create_table()?;
        for member in self.members {
            let entry = lua.create_table()?;
            entry.set(
                "kind",
                match member.kind {
                    MemberKind::Field => "field",
                    MemberKind::Method => "method",
                },
            )?;
            entry.set(
                "args",
                lua.create_sequence_from(member.args.iter().copied())?,
            )?;
            entry.set("doc", member.doc)?;
            members.set(member.name, entry)?;
        }
        spec.set("members", members)?;
        Ok(spec)
    }
}
