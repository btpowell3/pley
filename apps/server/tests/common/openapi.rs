//! Pley's API held to its description, apps/server/openapi: the files read
//! into types, and the check that every router of the tests goes through
//! ([`described`]), on what the server answers and, when it did what was
//! asked, on what it was sent.
//!
//! A body is checked closed: a field the description lacks is as wrong as one
//! it has with another type. Published, the same description is open, as
//! clients skip fields they don't know. JSON Schema can't say both, which is
//! why this checks on its own, and only the keywords [`Schema`] has: any
//! other fails as the files are read.
//!
//! Something wrong fails the test that asked. To see all of it in one run
//! instead, set `PLEY_OPENAPI_REPORT` to a folder and run the whole suite.
//! Its `problems.tsv` then has a line for each problem: the operation, the
//! status, the place, what is wrong, and the first test that met it. Its
//! `checked` folder has an empty file for each operation and status that was
//! checked, such as `getItem.200`, so what is missing there was never tried.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

use axum::Router;
use axum::body::{Body, HttpBody, to_bytes};
use axum::extract::{MatchedPath, Request};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::{Next, from_fn};
use axum::response::Response;
use futures::TryStreamExt;
use serde::de::{DeserializeOwned, IntoDeserializer};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use url::form_urlencoded;

/// The files, each with its text: what every area shares, then the areas.
macro_rules! files {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_str!(concat!("../../openapi/", $name)))),*]
    };
}

pub const FILES: &[(&str, &str)] = files![
    "openapi.yaml",
    "account.yaml",
    "oauth.yaml",
    "users.yaml",
    "libraries.yaml",
    "collections.yaml",
    "items.yaml",
    "browse.yaml",
    "playlists.yaml",
    "requests.yaml",
    "playback.yaml",
    "sessions.yaml",
    "live.yaml",
    "system.yaml",
    "import.yaml",
];

/// Described though it isn't under `/api`.
pub const METADATA: (&str, &str) = ("GET", "/.well-known/oauth-authorization-server");

/// What tests send that the server skips or takes as nothing, to show that it
/// does: the operation, the place, and how the check's words for it start.
/// From here it looks the same as something the description forgot, so each
/// is listed under the test that sends it, and anything else fails.
pub const SENT_ON_PURPOSE: &[(&str, &str, &str)] = &[
    // library::metadata_edits_are_checked_and_cleaned: genres that aren't text are dropped.
    ("PATCH /api/items/{id}", "request/genres/*", "a whole number"),
    // lists::lists_carry_synopses_when_asked: a query that asks for nothing.
    ("GET /api/hubs/home", "query", "\"x\""),
    ("GET /api/items/{id}/children", "query", "\"x\""),
    ("GET /api/collections/{id}", "query", "\"x\""),
    ("GET /api/playlists/{id}", "query", "\"x\""),
    // oauth::codes_work_once_and_only_with_their_verifier: an empty secret,
    // as some libraries send. Any other is refused.
    ("POST /api/oauth/token", "request", "\"client_secret\""),
    // remote_control: commands and a kind of device that only a newer app knows.
    ("POST /api/playback", "request/controls/*", "\"rewind\""),
    ("POST /api/playback", "request/controls/*", "a whole number"),
    ("POST /api/playback", "request/device_kind", "\"fridge\""),
    ("POST /api/live/channels/{id}/watch", "request/controls/*", "\"fly\""),
    // settings_caps::a_choice_saved_before_keeps_loading_and_saving: the
    // settings sent back whole, with what they only say.
    ("PUT /api/settings", "request", "\"opensubtitles_password_set\""),
    ("PUT /api/settings", "request", "\"radarr_api_key_set\""),
    ("PUT /api/settings", "request", "\"sonarr_api_key_set\""),
];

const JSON: &str = "application/json";
const FORM: &str = "application/x-www-form-urlencoded";
const EVENTS: &str = "text/event-stream";

// ------------------------------------------------------------------ the files

pub type Map<T> = BTreeMap<String, T>;

/// openapi.yaml.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shared {
    pub openapi: String,
    pub info: Info,
    pub servers: Vec<Value>,
    pub tags: Vec<Tag>,
    pub components: Components,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Info {
    pub title: String,
    pub version: String,
    pub description: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tag {
    pub name: String,
    pub description: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Components {
    pub security_schemes: Map<Value>,
    pub parameters: Map<Parameter>,
    pub responses: Map<Answer>,
    pub schemas: Map<Schema>,
}

/// The file of an area.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Area {
    paths: Map<Map<Operation>>,
    components: AreaComponents,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AreaComponents {
    schemas: Map<Schema>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Operation {
    pub operation_id: String,
    pub tags: Vec<String>,
    pub summary: String,
    pub description: Option<String>,
    #[serde(default)]
    pub deprecated: bool,
    pub security: Vec<Map<Vec<String>>>,
    #[serde(default)]
    pub parameters: Vec<Parameter>,
    pub request_body: Option<RequestBody>,
    pub responses: Map<Answer>,
}

/// A parameter, or a reference to one of openapi.yaml's.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Parameter {
    #[serde(rename = "$ref")]
    pub reference: Option<String>,
    pub name: String,
    #[serde(rename = "in")]
    pub place: String,
    pub description: String,
    pub required: bool,
    pub deprecated: bool,
    pub schema: Option<Schema>,
    pub explode: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestBody {
    pub description: Option<String>,
    pub required: bool,
    pub content: Map<Media>,
}

/// An answer, or a reference to one of openapi.yaml's.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Answer {
    #[serde(rename = "$ref")]
    pub reference: Option<String>,
    pub description: String,
    pub headers: Map<Header>,
    pub content: Map<Media>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    pub description: String,
    pub schema: Schema,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Media {
    pub schema: Option<Schema>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default, rename_all = "camelCase")]
pub struct Schema {
    #[serde(rename = "$ref")]
    pub reference: Option<String>,
    #[serde(rename = "type", deserialize_with = "one_or_more")]
    pub types: Vec<Type>,
    pub properties: Map<Schema>,
    pub required: Vec<String>,
    pub items: Option<Box<Schema>>,
    #[serde(rename = "enum")]
    pub values: Option<Vec<Value>>,
    #[serde(rename = "const", deserialize_with = "even_null")]
    pub constant: Option<Value>,
    pub all_of: Vec<Schema>,
    pub one_of: Vec<Schema>,
    pub discriminator: Option<Discriminator>,
    pub additional_properties: Option<Additional>,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    // For readers: only that they are written right is checked, and that
    // the examples and the default are what the rest describes.
    pub description: Option<String>,
    pub title: Option<String>,
    pub format: Option<String>,
    #[serde(deserialize_with = "even_null")]
    pub default: Option<Value>,
    pub deprecated: bool,
    pub examples: Vec<Value>,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Type {
    String,
    Integer,
    Number,
    Boolean,
    Array,
    Object,
    Null,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Discriminator {
    pub property_name: String,
    pub mapping: Map<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Additional {
    Any(bool),
    Of(Box<Schema>),
}

/// `type`: a name, or a list of them.
fn one_or_more<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Type>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Names {
        One(String),
        More(Vec<String>),
    }
    let names = match Names::deserialize(from)? {
        Names::One(name) => vec![name],
        Names::More(names) => names,
    };
    names.into_iter().map(|name| Type::deserialize(name.into_deserializer())).collect()
}

/// A value that may be `null`, which an `Option` alone takes for none.
fn even_null<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(from).map(Some)
}

impl Schema {
    /// The schemas written in this one, one level down.
    pub fn parts(&self) -> impl Iterator<Item = &Schema> {
        let additional = match &self.additional_properties {
            Some(Additional::Of(schema)) => Some(&**schema),
            _ => None,
        };
        let parts = self.properties.values().chain(&self.all_of).chain(&self.one_of);
        parts.chain(self.items.as_deref()).chain(additional)
    }

    /// The schema of `oneOf` that `value` is of: the one its discriminator
    /// names, or else the one beside `null`.
    fn chosen(&self, value: &Value) -> Option<&Schema> {
        let null = |schema: &&Schema| schema.types == [Type::Null];
        match &self.discriminator {
            _ if value.is_null() => self.one_of.iter().find(null),
            None => self.one_of.iter().find(|schema| !null(schema)),
            Some(by) => {
                let reference = by.mapping.get(value.get(&by.property_name)?.as_str()?)?;
                self.one_of.iter().find(|schema| schema.reference.as_ref() == Some(reference))
            }
        }
    }
}

impl Type {
    /// Whether `value` is one. `1.0` is no integer: many clients can't read
    /// it as one.
    fn has(self, value: &Value) -> bool {
        match self {
            Type::String => value.is_string(),
            Type::Integer => value.is_i64() || value.is_u64(),
            Type::Number => value.is_number(),
            Type::Boolean => value.is_boolean(),
            Type::Array => value.is_array(),
            Type::Object => value.is_object(),
            Type::Null => value.is_null(),
        }
    }
}

/// The files, joined.
pub struct Description {
    pub shared: Shared,
    /// By method and path (`GET /api/items/{id}`), each with its file.
    pub operations: Map<(&'static str, Operation)>,
    /// By name, each with its file.
    pub schemas: Map<(&'static str, Schema)>,
}

impl Description {
    /// Reads `files`, the shared one first. An error names all of the files
    /// that can't be read, and why.
    pub fn read(files: &[(&'static str, &str)]) -> Result<Self, String> {
        let (shared, areas) = files.split_first().expect("the shared file");
        let mut wrong = Vec::new();
        let mut operations = Map::new();
        let mut schemas = Map::new();
        let mut add = |file, own: Map<Schema>, wrong: &mut Vec<String>| {
            for (name, schema) in own {
                if let Some((other, _)) = schemas.insert(name.clone(), (file, schema)) {
                    wrong.push(format!("openapi/{file}: openapi/{other} has the schema {name} too"));
                }
            }
        };
        let mut shared: Option<Shared> = parse(shared).map_err(|err| wrong.push(err)).ok();
        if let Some(shared) = &mut shared {
            add(files[0].0, std::mem::take(&mut shared.components.schemas), &mut wrong);
        }
        for area in areas {
            let Area { paths, components } = match parse(area) {
                Ok(area) => area,
                Err(err) => {
                    wrong.push(err);
                    continue;
                }
            };
            add(area.0, components.schemas, &mut wrong);
            for (path, methods) in paths {
                for (method, operation) in methods {
                    let route = format!("{} {path}", method.to_uppercase());
                    if let Some((other, _)) = operations.insert(route.clone(), (area.0, operation)) {
                        wrong.push(format!("openapi/{}: openapi/{other} has {route} too", area.0));
                    }
                }
            }
        }
        match shared {
            Some(shared) if wrong.is_empty() => Ok(Self { shared, operations, schemas }),
            _ => Err(format!("{}\n`bun scripts/openapi.mjs --check` may say more", wrong.join("\n"))),
        }
    }

    /// The schema `reference` leads to, and where it is.
    pub fn schema(&self, reference: &str) -> Option<(Home<'_>, &Schema)> {
        let name = reference.strip_prefix("#/components/schemas/")?;
        let (name, (file, schema)) = self.schemas.get_key_value(name)?;
        Some((Home { name: Some(name), file }, schema))
    }

    /// The parameters of `operation`, those it refers to among them.
    pub fn parameters<'a>(&'a self, operation: &'a Operation) -> impl Iterator<Item = &'a Parameter> {
        operation.parameters.iter().filter_map(|parameter| match &parameter.reference {
            Some(reference) => {
                self.shared.components.parameters.get(reference.strip_prefix("#/components/parameters/")?)
            }
            None => Some(parameter),
        })
    }

    /// The answer `operation` describes for `status`: errors it doesn't
    /// list are its `default`.
    fn answer<'a>(&'a self, operation: &'a Operation, status: StatusCode) -> Option<&'a Answer> {
        let error = status.is_client_error() || status.is_server_error();
        let answers = &operation.responses;
        let answer = answers.get(status.as_str()).or_else(|| answers.get("default").filter(|_| error))?;
        match &answer.reference {
            Some(reference) => self.shared.components.responses.get(reference.strip_prefix("#/components/responses/")?),
            None => Some(answer),
        }
    }

    /// What is wrong with `value`, which `schema`, written in `home`, should
    /// describe. `place` is where the value is.
    pub fn problems(&self, value: &Value, schema: &Schema, place: &str, home: Home) -> Vec<Problem> {
        let mut check = ValueCheck { description: self, problems: Vec::new() };
        check.closed(value, schema, place, home);
        check.problems
    }

    /// Adds the fields `schema` describes of `value` to `names`. False when
    /// it takes any field, or when which it takes can't be told: the check of
    /// the value has said why.
    fn field_names<'a>(&'a self, schema: &'a Schema, value: &Value, names: &mut HashSet<&'a str>) -> bool {
        if matches!(schema.additional_properties, Some(Additional::Of(_) | Additional::Any(true))) {
            return false;
        }
        names.extend(schema.properties.keys().map(String::as_str));
        let mut parts: Vec<&Schema> = schema.all_of.iter().collect();
        if let Some(reference) = &schema.reference {
            let Some((_, schema)) = self.schema(reference) else { return false };
            parts.push(schema);
        }
        if !schema.one_of.is_empty() {
            let Some(schema) = schema.chosen(value) else { return false };
            parts.push(schema);
        }
        parts.into_iter().all(|part| self.field_names(part, value, names))
    }
}

fn parse<T: DeserializeOwned>((file, text): &(&str, &str)) -> Result<T, String> {
    serde_norway::from_str(text).map_err(|err| format!("openapi/{file}: {err}"))
}

// ------------------------------------------------------------------ values

/// Where a schema is written: the named one it is part of, if any, and the
/// file.
#[derive(Clone, Copy)]
pub struct Home<'a> {
    pub name: Option<&'a str>,
    pub file: &'a str,
}

impl fmt::Display for Home<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if let Some(name) = self.name {
            write!(f, "{name} in ")?;
        }
        write!(f, "openapi/{}", self.file)
    }
}

/// What is wrong, and where: `/files/0/streams/1` in an answer (empty for
/// all of it), `request/device` in a body the server took, or `query`.
#[derive(Debug, PartialEq)]
pub struct Problem {
    pub place: String,
    pub text: String,
}

impl Problem {
    fn at(place: &str, text: impl Into<String>) -> Self {
        Self { place: place.to_owned(), text: text.into() }
    }

    /// The place, with `*` for each number of a list: the same problem in
    /// another title of the list is the same problem.
    fn anywhere(&self) -> String {
        let parts = self.place.split('/').map(|part| if part.parse::<u64>().is_ok() { "*" } else { part });
        parts.collect::<Vec<_>>().join("/")
    }

    /// Whether a test sends this to `route` on purpose.
    fn on_purpose(&self, route: &str) -> bool {
        let place = self.anywhere();
        SENT_ON_PURPOSE.iter().any(|(of, at, text)| *of == route && *at == place && self.text.starts_with(text))
    }
}

struct ValueCheck<'a> {
    description: &'a Description,
    problems: Vec<Problem>,
}

impl ValueCheck<'_> {
    fn wrong(&mut self, place: &str, text: String, home: Home) {
        self.problems.push(Problem::at(place, format!("{text} ({home})")));
    }

    /// Checks `value` against `schema`, and that `schema` describes every
    /// field `value` has. That is asked once, of the whole schema: a part of
    /// `allOf` doesn't know the fields of the others.
    fn closed(&mut self, value: &Value, schema: &Schema, place: &str, home: Home) {
        self.open(value, schema, place, home);
        let Some(fields) = value.as_object() else { return };
        let home = schema.reference.as_ref().and_then(|to| self.description.schema(to)).map_or(home, |(home, _)| home);
        let mut names = HashSet::new();
        if self.description.field_names(schema, value, &mut names) {
            for name in fields.keys().filter(|name| !names.contains(name.as_str())) {
                self.wrong(place, format!("\"{name}\" isn't described"), home);
            }
        }
    }

    /// Checks `value` against `schema`, which needn't describe every field.
    fn open(&mut self, value: &Value, schema: &Schema, place: &str, home: Home) {
        if let Some(reference) = &schema.reference {
            let description = self.description;
            match description.schema(reference) {
                Some((home, schema)) => self.open(value, schema, place, home),
                None => self.wrong(place, format!("no file has {reference}"), home),
            }
        }
        for part in &schema.all_of {
            self.open(value, part, place, home);
        }
        if !schema.one_of.is_empty() {
            match schema.chosen(value) {
                Some(one) => self.open(value, one, place, home),
                None => self.wrong(place, format!("no schema of `oneOf` is for {}", shown(value)), home),
            }
        }
        if !schema.types.is_empty() && !schema.types.iter().any(|one| one.has(value)) {
            let types: Vec<String> = schema.types.iter().map(|one| format!("{one:?}").to_lowercase()).collect();
            let text = format!("{} where the type is {}", kind_of(value), types.join(" or "));
            return self.wrong(place, text, home);
        }
        if schema.values.as_ref().is_some_and(|values| !values.contains(value)) {
            self.wrong(place, format!("{} isn't in `enum`", shown(value)), home);
        }
        if let Some(constant) = schema.constant.as_ref().filter(|constant| *constant != value) {
            self.wrong(place, format!("{} where `const` is {constant}", shown(value)), home);
        }
        if let Some(number) = value.as_f64() {
            if let Some(minimum) = schema.minimum.filter(|minimum| number < *minimum) {
                self.wrong(place, format!("{value} is less than {minimum}"), home);
            }
            if let Some(maximum) = schema.maximum.filter(|maximum| number > *maximum) {
                self.wrong(place, format!("{value} is more than {maximum}"), home);
            }
        }
        if let (Some(values), Some(items)) = (value.as_array(), &schema.items) {
            for (i, value) in values.iter().enumerate() {
                self.closed(value, items, &format!("{place}/{i}"), home);
            }
        }
        let Some(fields) = value.as_object() else { return };
        for name in schema.required.iter().filter(|name| !fields.contains_key(*name)) {
            self.wrong(place, format!("\"{name}\" is in `required` and isn't there"), home);
        }
        for (name, value) in fields {
            let additional = match &schema.additional_properties {
                Some(Additional::Of(schema)) => Some(&**schema),
                _ => None,
            };
            if let Some(schema) = schema.properties.get(name).or(additional) {
                self.closed(value, schema, &format!("{place}/{name}"), home);
            }
        }
    }
}

/// `value` as JSON, the start of it when it is long.
fn shown(value: &Value) -> String {
    let text = value.to_string();
    match text.char_indices().nth(60) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(number) if number.is_f64() => "a number with decimals",
        Value::Number(_) => "a whole number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

// ------------------------------------------------------------------ requests and answers

/// What a request sends that its operation describes.
struct Sent {
    /// The names in its query.
    query: Vec<String>,
    /// Whether it has no body at all.
    no_body: bool,
    /// Its media type and its fields, when it is JSON or a form.
    body: Option<(&'static str, Value)>,
}

impl Sent {
    /// Reads `request`, and answers it as it was.
    async fn read(request: Request) -> (Self, Request) {
        let query = request.uri().query().unwrap_or_default();
        let query = form_urlencoded::parse(query.as_bytes()).map(|(name, _)| name.into_owned()).collect();
        let media = match media_type(request.headers()).as_deref() {
            Some(JSON) => JSON,
            Some(FORM) => FORM,
            // Pictures and files, whose bytes nothing describes.
            _ => {
                let no_body = request.body().size_hint().exact() == Some(0);
                return (Self { query, no_body, body: None }, request);
            }
        };
        let (parts, body) = request.into_parts();
        let bytes = to_bytes(body, usize::MAX).await.expect("the request's body");
        let value = if media == JSON {
            serde_json::from_slice(&bytes).ok()
        } else {
            let fields = form_urlencoded::parse(&bytes);
            Some(fields.map(|(name, value)| (name.into_owned(), Value::String(value.into_owned()))).collect())
        };
        let sent = Self { query, no_body: bytes.is_empty(), body: value.map(|value| (media, value)) };
        (sent, Request::from_parts(parts, Body::from(bytes)))
    }
}

impl Description {
    /// What is wrong with a request that `operation`, of `file`, did as asked:
    /// whatever it was sent, it takes.
    fn request_problems(&self, sent: &Sent, operation: &Operation, file: &str) -> Vec<Problem> {
        let home = Home { name: None, file };
        let mut problems = Vec::new();
        let parameters: Vec<_> = self.parameters(operation).filter(|parameter| parameter.place == "query").collect();
        for name in &sent.query {
            // A session's token may be in any address: the scheme `session` says so.
            if name != "token" && !parameters.iter().any(|parameter| parameter.name == *name) {
                problems.push(Problem::at("query", format!("\"{name}\" isn't described ({home})")));
            }
        }
        for Parameter { name, .. } in parameters.iter().filter(|parameter| parameter.required) {
            if !sent.query.contains(name) {
                problems
                    .push(Problem::at("query", format!("\"{name}\" is `required`, and it went well without ({home})")));
            }
        }
        let described = operation.request_body.as_ref();
        if sent.no_body && described.is_some_and(|body| body.required) {
            problems.push(Problem::at("request", format!("the body is `required`, and it went well without ({home})")));
        }
        if let Some((media, value)) = &sent.body {
            match described.and_then(|body| body.content.get(*media)) {
                Some(Media { schema: Some(schema) }) => {
                    let mut wrong = self.problems(value, schema, "request", home);
                    if *media == FORM {
                        // A form's values are text, numbers too: its names are what can be wrong.
                        wrong.retain(|problem| problem.place == "request");
                    }
                    problems.extend(wrong);
                }
                Some(_) => {}
                // Tests send `{}` to every POST alike.
                None if value.is_null() || value.as_object().is_some_and(|fields| fields.is_empty()) => {}
                None => problems.push(Problem::at("request", format!("a body of {media} isn't described ({home})"))),
            }
        }
        problems
    }

    /// The schema for the body of an answer of `media`, if there is one, and
    /// what is wrong with the answer apart from its body. `empty`: the body
    /// has nothing in it.
    fn answer_schema<'a>(
        &'a self,
        operation: &'a Operation,
        file: &str,
        status: StatusCode,
        media: Option<&str>,
        empty: bool,
    ) -> (Option<&'a Schema>, Vec<Problem>) {
        let home = Home { name: None, file };
        let wrong = |text: String| (None, vec![Problem::at("", format!("{text} ({home})"))]);
        let Some(answer) = self.answer(operation, status) else {
            return wrong("the status isn't described".into());
        };
        // Said once, in the description's introduction: what axum answers to
        // a body, a query or a path that doesn't parse, before any handler.
        if media == Some("text/plain") && matches!(status.as_u16(), 400 | 413 | 415 | 422) {
            return (None, Vec::new());
        }
        // A `Content-Type` alone is no body: a range past the end of a file
        // answers the file's.
        if answer.content.is_empty() && empty {
            return (None, Vec::new());
        }
        let Some(media) = media else { return wrong("there is no `Content-Type`".into()) };
        let any = media.split_once('/').map(|(kind, _)| format!("{kind}/*")).unwrap_or_default();
        match answer.content.get(media).or_else(|| answer.content.get(&any)) {
            Some(content) => (content.schema.as_ref(), Vec::new()),
            None => wrong(format!("a body of {media} isn't described")),
        }
    }
}

/// The `Content-Type`, without its parameters.
fn media_type(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::CONTENT_TYPE)?.to_str().ok()?;
    Some(value.split(';').next().unwrap_or_default().trim().to_ascii_lowercase())
}

// ------------------------------------------------------------------ the layer

/// Checks what goes through a router against a description.
pub struct Checker {
    pub description: Description,
    /// The folder what is wrong is written to, rather than failing the test.
    report: Option<PathBuf>,
    /// What this process has written there.
    written: Mutex<HashSet<String>>,
}

static CHECKER: LazyLock<Result<Checker, String>> = LazyLock::new(|| {
    let report = std::env::var_os("PLEY_OPENAPI_REPORT").filter(|folder| !folder.is_empty());
    Description::read(FILES).map(|description| Checker::new(description, report.map(PathBuf::from)))
});

fn checker() -> &'static Checker {
    CHECKER.as_ref().unwrap_or_else(|wrong| panic!("{wrong}"))
}

/// The description of Pley's API.
pub fn description() -> &'static Description {
    &checker().description
}

/// Pley's API as the tests call it: all it answers is checked against
/// apps/server/openapi.
pub fn described(api: Router) -> Router {
    checker().over(api)
}

impl Checker {
    pub fn new(description: Description, report: Option<PathBuf>) -> Self {
        if let Some(folder) = &report {
            std::fs::create_dir_all(folder.join("checked")).expect("the report's folder");
        }
        Self { description, report, written: Mutex::default() }
    }

    /// `router`, checked. The layer runs once a route has matched, so it
    /// knows the operation by the route's own path.
    pub fn over(&'static self, router: Router) -> Router {
        router.layer(from_fn(move |request, next| self.check(request, next)))
    }

    async fn check(&'static self, request: Request, next: Next) -> Response {
        let path = request.extensions().get::<MatchedPath>().map(|path| path.as_str().to_owned());
        // The compatible APIs and the web app's pages match no route of the
        // API, nor does an address that isn't there. `OPTIONS` is how a
        // browser asks whether it may call.
        let path = path.filter(|path| (path.starts_with("/api/") && !path.contains("{*")) || path == METADATA.1);
        let Some(path) = path.filter(|_| request.method() != Method::OPTIONS) else { return next.run(request).await };
        let head = request.method() == Method::HEAD;
        let route = format!("{} {path}", if head { "GET" } else { request.method().as_str() });
        let (sent, request) = Sent::read(request).await;

        let response = next.run(request).await;
        let status = response.status();
        // Any address may answer these, as the description's introduction says.
        if matches!(status, StatusCode::METHOD_NOT_ALLOWED | StatusCode::REQUEST_TIMEOUT) {
            return response;
        }
        let Some((file, operation)) = self.description.operations.get(&route) else {
            self.tell(&route, None, status, vec![Problem::at("", "no file of apps/server/openapi describes it")]);
            return response;
        };
        let mut problems = Vec::new();
        if status.is_success() {
            problems = self.description.request_problems(&sent, operation, file);
            problems.retain(|problem| !problem.on_purpose(&route));
        }
        let (parts, mut body) = response.into_parts();
        let media = media_type(&parts.headers);
        let empty = head || body.size_hint().exact() == Some(0);
        let (schema, wrong) = self.description.answer_schema(operation, file, status, media.as_deref(), empty);
        problems.extend(wrong);
        // A compressed body is the same one, which another test gets plain.
        let plain = !head && !parts.headers.contains_key(header::CONTENT_ENCODING);
        if let Some(schema) = schema.filter(|_| plain) {
            let home = Home { name: None, file };
            if media.as_deref() == Some(JSON) {
                let bytes = to_bytes(body, usize::MAX).await.expect("the answer's body");
                match serde_json::from_slice(&bytes) {
                    Ok(value) => problems.extend(self.description.problems(&value, schema, "", home)),
                    Err(err) => problems.push(Problem::at("", format!("the body isn't JSON: {err} ({home})"))),
                }
                body = Body::from(bytes);
            } else if media.as_deref() == Some(EVENTS) {
                let tell = {
                    let route = route.clone();
                    move |problems| self.tell(&route, Some(operation), status, problems)
                };
                body = events(body, move |event| tell(self.description.problems(event, schema, "", home)));
            }
        }
        self.tell(&route, Some(operation), status, problems);
        Response::from_parts(parts, body)
    }

    /// Fails the test, or writes to the report, when there are `problems`.
    fn tell(&self, route: &str, operation: Option<&Operation>, status: StatusCode, problems: Vec<Problem>) {
        let status = status.as_str();
        let Some(folder) = &self.report else {
            let lines = problems.iter().map(|Problem { place, text }| match place.as_str() {
                "" => format!("\n{route} {status}: {text}"),
                place => format!("\n{route} {status} at {place}: {text}"),
            });
            let lines: String = lines.collect();
            assert!(lines.is_empty(), "this isn't as apps/server/openapi describes it:{lines}");
            return;
        };
        // One line at a time, whole, added at the end: tests in other
        // processes write to the same files.
        let add = |file: &str, line: &str| {
            let mut file = std::fs::File::options().append(true).create(true).open(folder.join(file)).expect(file);
            file.write_all(line.as_bytes()).expect("the report");
        };
        let mut written = self.written.lock().unwrap();
        if let Some(Operation { operation_id, .. }) = operation {
            let marker = format!("checked/{operation_id}.{status}");
            if written.insert(marker.clone()) {
                add(&marker, "");
            }
        }
        for problem in problems {
            let Problem { place, text } = &problem;
            if written.insert(format!("{route}\t{status}\t{}\t{text}", problem.anywhere())) {
                add("problems.tsv", &format!("{route}\t{status}\t{place}\t{text}\t{}\n", test_name()));
            }
        }
    }
}

/// `body`, an event stream, with `check` run on the JSON of each event as it
/// goes by.
fn events(body: Body, check: impl Fn(&Value) + Send + 'static) -> Body {
    let mut pending = Vec::new();
    Body::from_stream(body.into_data_stream().inspect_ok(move |chunk| {
        pending.extend_from_slice(chunk);
        while let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            if let Some(data) = line.strip_prefix(b"data:") {
                check(&serde_json::from_slice(data).expect("an event is JSON on one line"));
            }
        }
    }))
}

/// The test that runs: its thread has its name, except where the test
/// program runs one test alone, as cargo-nextest has it do.
fn test_name() -> String {
    let thread = std::thread::current().name().filter(|name| name.contains("::")).map(str::to_owned);
    thread.or_else(|| std::env::var("NEXTEST_TEST_NAME").ok()).unwrap_or_else(|| "a test".into())
}
