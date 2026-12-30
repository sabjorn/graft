//! Turns a [`PageModel`] into a single A2UI `createSurface` message.
//!
//! The Basic Catalog has 18 components and no notion of a heading, a hyperlink or a form, so
//! this is a translation rather than a transcription. Where the catalog has no equivalent,
//! the nearest renderable thing is used and the intent is carried in the surrounding
//! structure — a heading becomes bold `Text`, a link becomes a borderless `Button` whose
//! action names the href.
//!
//! Components are a flat adjacency list: children are referenced by id and never nested
//! inline, which is also what makes E15-E17's manipulation a map edit rather than a tree
//! rewrite.

use serde_json::{Map, Value, json};

use crate::page::{Block, FieldKind, GroupRole, PageModel};

/// The catalog every emitted surface declares.
pub const CATALOG_ID: &str = "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json";

/// The protocol version every emitted message declares.
pub const PROTOCOL_VERSION: &str = "1.0";

/// The id A2UI reserves for the surface's single root component.
pub const ROOT_ID: &str = "root";

/// Builds the `createSurface` message for a page model.
#[must_use]
pub fn emit_surface(model: &PageModel, surface_id: &str) -> Value {
    let mut builder = Builder::default();
    let children = builder.blocks(&model.blocks);

    // A2UI reserves `root` for the surface's child, so it is emitted last and by hand rather
    // than being allocated like everything else.
    builder.components.push(json!({
        "id": ROOT_ID,
        "component": "Column",
        "children": children,
    }));

    json!({
        "version": PROTOCOL_VERSION,
        "createSurface": {
            "surfaceId": surface_id,
            "catalogId": CATALOG_ID,
            "components": builder.components,
            "dataModel": {
                "page": { "url": model.url, "title": model.title },
                "fields": Value::Object(builder.fields),
            },
        },
    })
}

#[derive(Default)]
struct Builder {
    components: Vec<Value>,
    /// Backing store for input values, so that `TextField` and friends two-way bind into the
    /// data model rather than carrying a dead literal.
    fields: Map<String, Value>,
    next_id: usize,
}

impl Builder {
    /// Allocates an id and records a component, returning the id for a parent to reference.
    ///
    /// Ids must match A2UI's `ComponentId` pattern, which is XID-based: no hyphens, and the
    /// first character cannot be a digit. `c1`, `c2`, … satisfies it.
    fn push(&mut self, mut component: Map<String, Value>) -> String {
        self.next_id += 1;
        let id = format!("c{}", self.next_id);
        component.insert("id".to_owned(), json!(id));
        self.components.push(Value::Object(component));
        id
    }

    fn blocks(&mut self, blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .filter_map(|block| self.block(block))
            .collect()
    }

    /// Emits one block, returning the id a parent should reference.
    fn block(&mut self, block: &Block) -> Option<String> {
        match block {
            Block::Heading { level, text } => Some(self.heading(*level, text)),
            Block::Text { text } => Some(self.text(text)),
            Block::Image { src, alt } => Some(self.image(src, alt.as_deref())),
            Block::Link { href, text } => Some(self.link(href, text)),
            Block::Button { label } => Some(self.button(label)),
            Block::Field {
                kind,
                name,
                label,
                value,
            } => Some(self.field(*kind, name.as_deref(), label.as_deref(), value.as_deref())),
            Block::Form {
                action,
                method,
                children,
            } => self.form(action.as_deref(), method, children),
            Block::Group { role, children } => self.group(*role, children),
            Block::List { items, .. } => self.list(items),
        }
    }

    fn text(&mut self, text: &str) -> String {
        let mut component = Map::new();
        component.insert("component".to_owned(), json!("Text"));
        component.insert("text".to_owned(), json!(text));
        self.push(component)
    }

    /// Headings become `Text` emphasised with Markdown.
    ///
    /// Three dead ends got us here. The Basic Catalog has no heading component.
    /// `Text.variant` offers only `caption` and `body`, and `weight` is flex-grow within a Row
    /// or Column rather than font weight, so `"weight": "bold"` is a type error. And
    /// `@accessibility`, which the upstream `ComponentCommon` schema explicitly allows, is
    /// rejected at runtime: `a2ui-runtime` permits only `@path` and `@call` as `@`-prefixed
    /// keys, so a surface carrying it validates against the schema and then renders nothing.
    ///
    /// What is left is `Text`'s documented Markdown subset, which is inline-only: `**strong**`
    /// and `*em*`, no `#` headings. So `h1`-`h3` render strong and `h4`-`h6` emphasised. That
    /// is two levels of hierarchy where the page had six — lossy, as the catalog warns, but
    /// visible.
    fn heading(&mut self, level: u8, text: &str) -> String {
        // Markdown markers already in the text would nest into the ones we add and the parser
        // would read the result as literal asterisks, so emphasis is skipped rather than
        // mangling the heading.
        if text.contains('*') || text.contains('`') {
            return self.text(text);
        }
        let marker = if level <= 3 { "**" } else { "*" };
        self.text(&format!("{marker}{text}{marker}"))
    }

    fn image(&mut self, src: &str, alt: Option<&str>) -> String {
        let mut component = Map::new();
        component.insert("component".to_owned(), json!("Image"));
        component.insert("url".to_owned(), json!(src));
        if let Some(alt) = alt {
            component.insert("description".to_owned(), json!(alt));
        }
        self.push(component)
    }

    /// A link is a borderless button: the catalog has no anchor, and `borderless` is
    /// documented as "makes its child content appear like a clickable link".
    ///
    /// The href survives in the action's context, so following it stays possible even though
    /// the catalog cannot express navigation itself.
    fn link(&mut self, href: &str, text: &str) -> String {
        let child = self.text(text);
        let mut component = Map::new();
        component.insert("component".to_owned(), json!("Button"));
        component.insert("child".to_owned(), json!(child));
        component.insert("variant".to_owned(), json!("borderless"));
        component.insert(
            "action".to_owned(),
            json!({ "event": { "name": "navigate", "context": { "href": href } } }),
        );
        self.push(component)
    }

    fn button(&mut self, label: &str) -> String {
        let child = self.text(label);
        let mut component = Map::new();
        component.insert("component".to_owned(), json!("Button"));
        component.insert("child".to_owned(), json!(child));
        component.insert(
            "action".to_owned(),
            json!({ "event": { "name": "activate", "context": { "label": label } } }),
        );
        self.push(component)
    }

    /// Emits an input, binding its value into the data model.
    ///
    /// Every input component in the catalog requires `value`, and a literal there would be
    /// write-once. A `@path` binding is what makes the input two-way, and allocating the slot
    /// here is what populates `dataModel`.
    fn field(
        &mut self,
        kind: FieldKind,
        name: Option<&str>,
        label: Option<&str>,
        value: Option<&str>,
    ) -> String {
        let slot = self.field_slot(name, value, kind);
        let binding = json!({ "@path": format!("/fields/{slot}") });
        let label = label.or(name).unwrap_or("Field");

        let mut component = Map::new();
        component.insert("value".to_owned(), binding);
        match kind {
            FieldKind::Checkbox => {
                component.insert("component".to_owned(), json!("CheckBox"));
                component.insert("label".to_owned(), json!(label));
            }
            FieldKind::Choice => {
                component.insert("component".to_owned(), json!("ChoicePicker"));
                component.insert("label".to_owned(), json!(label));
                // The extractor does not read `<option>` elements, so the catalog's required
                // `options` array is emitted empty rather than invented.
                component.insert("options".to_owned(), json!([]));
            }
            FieldKind::Number => {
                component.insert("component".to_owned(), json!("Slider"));
                component.insert("label".to_owned(), json!(label));
                component.insert("min".to_owned(), json!(0));
                component.insert("max".to_owned(), json!(100));
            }
            FieldKind::Date => {
                component.insert("component".to_owned(), json!("DateTimeInput"));
                component.insert("label".to_owned(), json!(label));
                component.insert("enableDate".to_owned(), json!(true));
            }
            FieldKind::Text | FieldKind::LongText | FieldKind::Other => {
                component.insert("component".to_owned(), json!("TextField"));
                component.insert("label".to_owned(), json!(label));
            }
        }
        self.push(component)
    }

    /// Reserves a data-model slot for a field and seeds it with the element's initial value.
    fn field_slot(&mut self, name: Option<&str>, value: Option<&str>, kind: FieldKind) -> String {
        let base = name.map_or_else(
            || format!("field{}", self.fields.len() + 1),
            sanitise_slot_name,
        );

        // Two inputs can legitimately share a name; they must not share a slot.
        let mut slot = base.clone();
        let mut suffix = 2;
        while self.fields.contains_key(&slot) {
            slot = format!("{base}_{suffix}");
            suffix += 1;
        }

        let initial = match kind {
            FieldKind::Checkbox => json!(false),
            FieldKind::Number => json!(0),
            _ => json!(value.unwrap_or_default()),
        };
        self.fields.insert(slot.clone(), initial);
        slot
    }

    /// A form becomes a `Column` labelled with where it submits.
    ///
    /// The catalog has no form component and no submission model, so `action`/`method` are
    /// preserved as a caption rather than being silently dropped — B4 went to the trouble of
    /// extracting them.
    fn form(&mut self, action: Option<&str>, method: &str, children: &[Block]) -> Option<String> {
        let mut ids = Vec::new();
        if let Some(action) = action {
            ids.push(self.text(&format!("{} → {action}", method.to_uppercase())));
        }
        ids.extend(self.blocks(children));
        self.column(ids)
    }

    fn group(&mut self, role: GroupRole, children: &[Block]) -> Option<String> {
        let ids = self.blocks(children);
        if ids.is_empty() {
            return None;
        }
        // `Row` for navigation because a nav reads horizontally; everything else stacks.
        let component = if role == GroupRole::Navigation {
            "Row"
        } else {
            "Column"
        };
        let mut map = Map::new();
        map.insert("component".to_owned(), json!(component));
        map.insert("children".to_owned(), json!(ids));
        Some(self.push(map))
    }

    /// A repeated run becomes a `List` of `Column`s, one per item.
    ///
    /// The item wrapper is not optional: `List` takes child ids, so without it the items'
    /// blocks would flatten back into one undifferentiated run — exactly what B7 collapsed.
    fn list(&mut self, items: &[Vec<Block>]) -> Option<String> {
        let mut ids = Vec::new();
        for item in items {
            let blocks = self.blocks(item);
            if let Some(id) = self.column(blocks) {
                ids.push(id);
            }
        }
        if ids.is_empty() {
            return None;
        }
        let mut map = Map::new();
        map.insert("component".to_owned(), json!("List"));
        map.insert("children".to_owned(), json!(ids));
        Some(self.push(map))
    }

    fn column(&mut self, children: Vec<String>) -> Option<String> {
        if children.is_empty() {
            return None;
        }
        // A single child needs no wrapper, and wrapping it would only add a component for the
        // renderer to lay out and for a user to have to click through.
        if children.len() == 1 {
            return children.into_iter().next();
        }
        let mut map = Map::new();
        map.insert("component".to_owned(), json!("Column"));
        map.insert("children".to_owned(), json!(children));
        Some(self.push(map))
    }
}

/// Coerces an element's `name` into something usable as a data-model key.
fn sanitise_slot_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() || trimmed.starts_with(|c: char| c.is_ascii_digit()) {
        format!("f_{trimmed}")
    } else {
        trimmed.to_owned()
    }
}
