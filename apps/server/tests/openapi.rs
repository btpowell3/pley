//! The description of Pley's API (apps/server/openapi) has every route of
//! api/mod.rs, says who may call each, and is written as its readers need
//! it. That the server answers what it says is checked in every other test
//! (tests/common/openapi.rs), whose own check is tested here too.

use crate::common;

use std::collections::BTreeSet;

use axum::body::Body;
use axum::extract::Path;
use axum::http::{Method, Request, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use pley::auth::scopes::{APP_ROUTES, Need, Scope};
use pley::settings::SettingsPatch;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::app_tokens::{ADMIN, COOKIE_ONLY, FIRST_PARTY, PUBLIC, api_routes, concrete};
use common::TestApp;
use common::openapi::{
    Checker, Description, FILES, Home, METADATA, Map, Media, Operation, SENT_ON_PURPOSE, Schema, description,
};

// ------------------------------------------------------------------ the routes

/// The one `server` route that isn't for administrators alone: the rating
/// tables are any signed-in person's.
const SERVER_FOR_EVERYONE: (&str, &str) = ("GET", "/api/ratings/systems");

/// Who may call a route, as `security` says it: from APP_ROUTES and the
/// classes of tests/app_tokens.rs, which hold the server to them.
fn who_may_call(method: &str, path: &str) -> Vec<Map<Vec<String>>> {
    let one = |scheme: &str, names: &[&str]| -> Map<Vec<String>> {
        Map::from([(scheme.to_owned(), names.iter().map(|name| (*name).to_owned()).collect())])
    };
    let route = (method, path);
    let app = APP_ROUTES.iter().find(|(m, p, _)| (*m, *p) == route).map(|(_, _, need)| need);
    match app {
        Some(Need::AnyApp) => vec![one("session", &[]), one("app", &[])],
        Some(Need::Scope(scope)) => {
            let administrators = matches!(scope, Scope::Server | Scope::Approvals) && route != SERVER_FOR_EVERYONE;
            vec![one("session", if administrators { &["admin"] } else { &[] }), one("app", &[scope.name()])]
        }
        Some(Need::Either(first, second)) => {
            vec![one("session", &[]), one("app", &[first.name()]), one("app", &[second.name()])]
        }
        None if ADMIN.contains(&route) => vec![one("session", &["admin"])],
        None if FIRST_PARTY.contains(&route) => vec![one("session", &[])],
        None if COOKIE_ONLY.contains(&route) => vec![one("page", &[])],
        None if PUBLIC.contains(&route) || route == METADATA => Vec::new(),
        None => panic!("{method} {path} is in no class of tests/app_tokens.rs"),
    }
}

/// `security` as the files write it.
fn written(security: &[Map<Vec<String>>]) -> String {
    let one = |(scheme, names): (&String, &Vec<String>)| format!("{scheme}: [{}]", names.join(", "));
    let all: Vec<String> = security
        .iter()
        .map(|schemes| format!("{{{}}}", schemes.iter().map(one).collect::<Vec<_>>().join(", ")))
        .collect();
    format!("[{}]", all.join(", "))
}

/// Whether only an administrator's session may call it.
fn for_administrators(operation: &Operation) -> bool {
    operation.security.iter().any(|schemes| schemes.get("session").is_some_and(|roles| roles.contains(&"admin".into())))
}

/// The names in the braces of a path.
fn path_names(path: &str) -> Vec<&str> {
    path.split('{').skip(1).map(|rest| rest.split('}').next().unwrap()).collect()
}

/// What to start the description of a route from.
fn draft(method: &str, path: &str) -> String {
    let parameters: String = path_names(path)
        .iter()
        .map(|name| match *name {
            "id" => "        - $ref: '#/components/parameters/Id'\n".to_owned(),
            name => format!(
                "        - name: {name}\n          in: path\n          required: true\n          \
                 description: …\n          schema: {{type: string}}\n"
            ),
        })
        .collect();
    let parameters = if parameters.is_empty() { parameters } else { format!("      parameters:\n{parameters}") };
    format!(
        "  {path}:\n    {}:\n      operationId: …\n      tags: […]\n      summary: …\n      security: {}\n{parameters}      \
         responses:\n        '200':\n          description: …\n          content:\n            application/json:\n              \
         schema: {{$ref: '#/components/schemas/…'}}\n        default: {{$ref: '#/components/responses/Error'}}\n",
        method.to_lowercase(),
        written(&who_may_call(method, path)),
    )
}

#[test]
fn every_route_is_described() {
    let mut routes = api_routes();
    routes.push((METADATA.0.into(), METADATA.1.into()));
    let described = &description().operations;
    let missing: Vec<_> = routes.iter().filter(|(m, p)| !described.contains_key(&format!("{m} {p}"))).collect();
    let gone: Vec<_> =
        described.keys().filter(|route| !routes.iter().any(|(m, p)| **route == format!("{m} {p}"))).collect();
    let names: String = missing.iter().map(|(method, path)| format!("{method} {path}\n")).collect();
    // One draft shows the form; more would hide the list.
    let start = missing.first().map(|(method, path)| draft(method, path)).unwrap_or_default();
    assert!(
        missing.is_empty(),
        "{} routes aren't described in apps/server/openapi:\n{names}\nStart from this, in the file of the route's \
         area:\n\n{start}",
        missing.len()
    );
    assert!(gone.is_empty(), "described, and api/mod.rs has no such route: {gone:#?}");
    for (route, ..) in SENT_ON_PURPOSE {
        assert!(described.contains_key(*route), "SENT_ON_PURPOSE in tests/common/openapi.rs has {route}");
    }
}

#[test]
fn the_description_says_who_may_call() {
    let mut wrong = Vec::new();
    for (route, (file, operation)) in &description().operations {
        let (method, path) = route.split_once(' ').unwrap();
        let mut right = who_may_call(method, path);
        let mut said = operation.security.clone();
        right.sort();
        said.sort();
        if said != right {
            wrong.push(format!("openapi/{file}: {route}: `security` is {}", written(&who_may_call(method, path))));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // The scopes an app may ask for are the server's.
    let app = &description().shared.components.security_schemes["app"];
    let scopes = app["flows"]["authorizationCode"]["scopes"].as_object().unwrap();
    let scopes: BTreeSet<&str> = scopes.keys().map(String::as_str).collect();
    assert_eq!(scopes, Scope::ALL.map(Scope::name).into());
}

#[tokio::test]
async fn administrators_routes_refuse_others() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    // Requests are on, or `approvals` routes answer that they are off before
    // they look at who asks. Ann may not ask, so nothing goes to TMDB.
    let on = SettingsPatch { requests: Some(true), tmdb_api_key: Some("test".into()), ..Default::default() };
    app.state.settings.update(&app.state.db, on).await.unwrap();
    let (ann, _) = app.user(&admin, "ann", json!({"request_access": "off"})).await;
    let mut wrong = Vec::new();
    for (method, path) in api_routes() {
        if PUBLIC.contains(&(&*method, &*path)) {
            // No sign-in needed (and logout would end the session).
            continue;
        }
        let route = format!("{method} {path}");
        let Some((_, operation)) = description().operations.get(&route) else { continue };
        let request = Request::builder()
            .method(&*method)
            .uri(concrete(&path))
            .header(header::AUTHORIZATION, format!("Bearer {ann}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(if method == "GET" { "" } else { "{}" }))
            .unwrap();
        let response = app.api.clone().oneshot(request).await.unwrap();
        let status = response.status();
        // Only a refusal is read: the event stream doesn't end.
        let mut message = String::new();
        if status == StatusCode::FORBIDDEN {
            let bytes = axum::body::to_bytes(response.into_body(), 1 << 16).await.unwrap();
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            message = body["message"].as_str().unwrap().to_owned();
        }
        let refused =
            ["administrator rights required", "only administrators approve and decline requests"].contains(&&*message);
        match (for_administrators(operation), refused) {
            (true, false) => wrong.push(format!("{route} is for administrators, and answered {status} {message}")),
            (false, true) => wrong.push(format!("{route} is for administrators, and `security` doesn't say so")),
            _ => {}
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // Still signed in: every refusal above was for who asked.
    assert_eq!(app.get("/api/auth/me", &ann).await.status, StatusCode::OK);
}

// ------------------------------------------------------------------ the writing

#[test]
fn every_file_of_the_description_is_read() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("openapi");
    let files = std::fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let read: BTreeSet<String> = FILES.iter().map(|(name, _)| (*name).to_owned()).collect();
    assert_eq!(files.collect::<BTreeSet<_>>(), read, "FILES in tests/common/openapi.rs, and in scripts/openapi.mjs");
    // A key a mapping has twice: only this way of reading refuses it.
    for (name, text) in FILES {
        serde_norway::from_str::<serde_norway::Value>(text).unwrap_or_else(|err| panic!("openapi/{name}: {err}"));
    }
}

/// The schemas written in `content`.
fn schemas_in(content: &Map<Media>) -> impl Iterator<Item = &Schema> {
    content.values().filter_map(|media| media.schema.as_ref())
}

/// The schemas written in the parameters, the body and the answers of
/// `operation`.
fn schemas_of(operation: &Operation) -> Vec<&Schema> {
    let body = operation.request_body.iter().flat_map(|body| schemas_in(&body.content));
    let answers = operation.responses.values();
    let answers = answers
        .flat_map(|answer| schemas_in(&answer.content).chain(answer.headers.values().map(|header| &header.schema)));
    operation.parameters.iter().filter_map(|parameter| parameter.schema.as_ref()).chain(body).chain(answers).collect()
}

/// Every schema of the description that isn't part of another, with where it
/// is and what to call it.
fn all_schemas(description: &Description) -> Vec<(String, Home<'_>, &Schema)> {
    let mut all = Vec::new();
    for (name, (file, schema)) in &description.schemas {
        all.push((name.clone(), Home { name: Some(name), file }, schema));
    }
    for (route, (file, operation)) in &description.operations {
        all.extend(schemas_of(operation).into_iter().map(|schema| (route.clone(), Home { name: None, file }, schema)));
    }
    let shared = &description.shared.components;
    let home = Home { name: None, file: FILES[0].0 };
    for (name, parameter) in &shared.parameters {
        all.extend(parameter.schema.iter().map(|schema| (name.clone(), home, schema)));
    }
    for (name, answer) in &shared.responses {
        all.extend(schemas_in(&answer.content).map(|schema| (name.clone(), home, schema)));
    }
    all
}

#[test]
fn names_are_in_order() {
    let description = description();
    let shared = &description.shared.components;
    let mut wrong = Vec::new();
    let mut ids = BTreeSet::new();
    let mut used: BTreeSet<&str> = BTreeSet::new();
    for (route, (file, operation)) in &description.operations {
        let mut say = |text: String| wrong.push(format!("openapi/{file}: {route}: {text}"));
        let id = &operation.operation_id;
        if !id.starts_with(|c: char| c.is_ascii_lowercase()) || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
            say(format!("the operationId {id} isn't camelCase"));
        }
        if !ids.insert(id) {
            say(format!("another operation is {id} too"));
        }
        match &operation.tags[..] {
            [tag] if description.shared.tags.iter().any(|one| one.name == *tag) => {}
            tags => say(format!("{tags:?} isn't one of openapi.yaml's tags")),
        }
        if operation.summary.trim().is_empty() || operation.summary.ends_with('.') {
            say("a summary is a few words, without a full stop".into());
        }
        if !operation.responses.contains_key("default") {
            say("`default` is missing: the error every operation may answer".into());
        }
        if !operation.responses.keys().any(|status| status.starts_with(['2', '3'])) {
            say("no answer is described but errors".into());
        }

        for parameter in &operation.parameters {
            match &parameter.reference {
                Some(reference) => {
                    used.insert(reference);
                }
                None if parameter.description.is_empty() || parameter.schema.is_none() => {
                    say(format!("{} has no description or no schema", parameter.name));
                }
                None => {}
            }
        }
        let mut described: Vec<&str> = Vec::new();
        for parameter in description.parameters(operation) {
            match parameter.place.as_str() {
                "path" if parameter.required => described.push(&parameter.name),
                "path" => say(format!("{} is of the path, so it is `required`", parameter.name)),
                "query" | "header" => {}
                place => say(format!("{} is in {place:?}, not path, query or header", parameter.name)),
            }
        }
        let mut in_path = path_names(route);
        in_path.sort();
        described.sort();
        if described != in_path {
            say(format!("the path has {in_path:?}, and {described:?} are described"));
        }
        for (status, answer) in &operation.responses {
            match &answer.reference {
                Some(reference) => {
                    used.insert(reference);
                }
                None if answer.description.is_empty() => say(format!("{status} has no description")),
                None => {}
            }
        }
    }

    // What the operations reach, through what they refer to.
    let mut left: Vec<&Schema> = description.operations.values().flat_map(|(_, one)| schemas_of(one)).collect();
    left.extend(shared.responses.values().flat_map(|answer| schemas_in(&answer.content)));
    while let Some(schema) = left.pop() {
        left.extend(schema.parts());
        if let Some(reference) = &schema.reference
            && used.insert(reference)
        {
            left.extend(description.schema(reference).map(|(_, schema)| schema));
        }
    }
    let parts = |kind: &'static str, names: Vec<&String>| -> Vec<String> {
        names.into_iter().map(|name| format!("#/components/{kind}/{name}")).collect()
    };
    let known: BTreeSet<String> = [
        parts("schemas", description.schemas.keys().collect()),
        parts("parameters", shared.parameters.keys().collect()),
        parts("responses", shared.responses.keys().collect()),
    ]
    .concat()
    .into_iter()
    .collect();
    let known: BTreeSet<&str> = known.iter().map(String::as_str).collect();
    wrong.extend(used.difference(&known).map(|reference| format!("no file has {reference}")));
    wrong.extend(known.difference(&used).map(|reference| format!("no operation uses {reference}")));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Whether `schema` has an example of its own, or that of what it refers to
/// or lists.
fn has_example(schema: &Schema) -> bool {
    !schema.examples.is_empty()
        || schema.reference.as_ref().is_some_and(|to| description().schema(to).is_some_and(|(_, one)| has_example(one)))
        || schema.one_of.iter().any(has_example)
        || schema.items.as_deref().is_some_and(has_example)
}

#[test]
fn examples_match() {
    let description = description();
    let mut wrong = Vec::new();
    for (name, home, schema) in all_schemas(description) {
        let mut left = vec![schema];
        while let Some(schema) = left.pop() {
            left.extend(schema.parts());
            for example in schema.examples.iter().chain(&schema.default) {
                for problem in description.problems(example, schema, "", home) {
                    wrong.push(format!("{name}, an example at {:?}: {}", problem.place, problem.text));
                }
            }
        }
    }
    for (route, (file, operation)) in &description.operations {
        for (status, answer) in operation.responses.iter().filter(|(status, _)| status.starts_with('2')) {
            let json = answer.content.get("application/json").and_then(|media| media.schema.as_ref());
            if json.is_some_and(|schema| !has_example(schema)) {
                wrong.push(format!("openapi/{file}: {route}: the schema {status} answers has no `examples`"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// ------------------------------------------------------------------ the check itself

/// The description of an area, beside Pley's own openapi.yaml.
fn read(area: &'static str) -> Result<Description, String> {
    Description::read(&[FILES[0], ("things.yaml", area)])
}

const THINGS: &str = r#"
paths:
  /api/things:
    get:
      operationId: listThings
      tags: [Items]
      summary: List things
      security: []
      parameters:
        - {name: kind, in: query, description: Which kind., schema: {type: string}}
      responses:
        '200':
          description: The things.
          content:
            application/json:
              schema: {type: array, items: {$ref: '#/components/schemas/Thing'}}
        default: {$ref: '#/components/responses/Error'}
    post:
      operationId: createThing
      tags: [Items]
      summary: Add a thing
      security: []
      requestBody:
        required: true
        content:
          application/json:
            schema: {$ref: '#/components/schemas/Thing'}
      responses:
        '204': {$ref: '#/components/responses/NoContent'}
        default: {$ref: '#/components/responses/Error'}
  /api/things/{id}:
    get:
      operationId: getThing
      tags: [Items]
      summary: Get a thing
      security: []
      parameters:
        - $ref: '#/components/parameters/Id'
      responses:
        '200':
          description: The thing.
          content:
            application/json:
              schema: {$ref: '#/components/schemas/Thing'}
        default: {$ref: '#/components/responses/Error'}
  /api/news:
    get:
      operationId: streamNews
      tags: [Items]
      summary: Hear what changes
      security: []
      responses:
        '200':
          description: The news.
          content:
            text/event-stream:
              schema: {$ref: '#/components/schemas/News'}
        default: {$ref: '#/components/responses/Error'}
components:
  schemas:
    Thing:
      type: object
      required: [id, note]
      properties:
        id: {type: integer, minimum: 1}
        note: {type: [string, "null"]}
        color: {type: string, enum: [red, blue]}
        sizes: {type: array, items: {$ref: '#/components/schemas/Size'}}
        counts: {type: object, additionalProperties: {type: integer}}
    Size:
      type: object
      required: [width]
      properties:
        width: {type: number, maximum: 10}
    BigThing:
      allOf:
        - $ref: '#/components/schemas/Thing'
        - type: object
          required: [weight, color]
          properties:
            weight: {type: integer}
    MaybeThing:
      oneOf: [{$ref: '#/components/schemas/Thing'}, {type: "null"}]
    News:
      oneOf: [{$ref: '#/components/schemas/Added'}, {$ref: '#/components/schemas/Gone'}]
      discriminator:
        propertyName: type
        mapping:
          added: '#/components/schemas/Added'
          gone: '#/components/schemas/Gone'
    Added:
      type: object
      required: [type, thing]
      properties:
        type: {type: string, const: added}
        thing: {$ref: '#/components/schemas/Thing'}
    Gone:
      type: object
      required: [type, id]
      properties:
        type: {type: string, const: gone}
        id: {type: integer}
"#;

/// What is wrong with `value` as the schema `name` of [`THINGS`].
fn wrong(name: &str, value: Value) -> Vec<String> {
    let things = read(THINGS).unwrap_or_else(|err| panic!("{err}"));
    let (home, schema) = things.schema(&format!("#/components/schemas/{name}")).unwrap();
    things.problems(&value, schema, "", home).into_iter().map(|one| format!("{}: {}", one.place, one.text)).collect()
}

/// Nothing wrong.
const RIGHT: [&str; 0] = [];

#[test]
fn a_field_missing_or_not_described_is_wrong() {
    assert_eq!(wrong("Thing", json!({"id": 1, "note": "n", "color": "red", "sizes": [{"width": 2.5}]})), RIGHT);
    assert_eq!(
        wrong("Thing", json!({"note": "n"})),
        [r#": "id" is in `required` and isn't there (Thing in openapi/things.yaml)"#]
    );
    // Where it is, and the schema to add it to.
    assert_eq!(
        wrong("Thing", json!({"id": 1, "note": "n", "sizes": [{"width": 1}, {"width": 1, "height": 2}]})),
        [r#"/sizes/1: "height" isn't described (Size in openapi/things.yaml)"#]
    );
}

#[test]
fn null_is_not_missing() {
    // Always there, and `null` without a value.
    assert_eq!(wrong("Thing", json!({"id": 1, "note": null})), RIGHT);
    assert_eq!(
        wrong("Thing", json!({"id": 1})),
        [r#": "note" is in `required` and isn't there (Thing in openapi/things.yaml)"#]
    );
    // Left out without a value, and never `null`.
    assert_eq!(
        wrong("Thing", json!({"id": 1, "note": null, "sizes": null})),
        ["/sizes: null where the type is array (Thing in openapi/things.yaml)"]
    );
    assert_eq!(wrong("MaybeThing", Value::Null), RIGHT);
    assert_eq!(wrong("MaybeThing", json!({"id": 1, "note": null})), RIGHT);
    assert_eq!(
        wrong("MaybeThing", json!({"id": 1, "note": null, "on": true})),
        [r#": "on" isn't described (MaybeThing in openapi/things.yaml)"#]
    );
}

#[test]
fn values_are_what_they_are_described_as() {
    let of = |field: &str, value: Value| {
        let mut thing = json!({"id": 1, "note": null});
        thing[field] = value;
        wrong("Thing", thing)
    };
    assert_eq!(of("id", json!(0)), ["/id: 0 is less than 1 (Thing in openapi/things.yaml)"]);
    assert_eq!(
        of("id", json!(1.0)),
        ["/id: a number with decimals where the type is integer (Thing in openapi/things.yaml)"]
    );
    assert_eq!(
        of("note", json!(3)),
        ["/note: a whole number where the type is string or null (Thing in openapi/things.yaml)"]
    );
    assert_eq!(of("color", json!("green")), [r#"/color: "green" isn't in `enum` (Thing in openapi/things.yaml)"#]);
    assert_eq!(
        of("sizes", json!([{"width": 10}, {"width": 11}])),
        ["/sizes/1/width: 11 is more than 10 (Size in openapi/things.yaml)"]
    );
    // A map: any name, each value checked.
    assert_eq!(
        of("counts", json!({"a": 1, "b": "2"})),
        ["/counts/b: a string where the type is integer (Thing in openapi/things.yaml)"]
    );
}

#[test]
fn all_of_is_one_object() {
    // Each part's fields are the whole's, and one part may ask for another's.
    assert_eq!(wrong("BigThing", json!({"id": 1, "note": null, "weight": 5, "color": "red"})), RIGHT);
    assert_eq!(
        wrong("BigThing", json!({"id": 1, "note": null, "weight": "5", "size": 5})),
        [
            r#": "color" is in `required` and isn't there (BigThing in openapi/things.yaml)"#,
            "/weight: a string where the type is integer (BigThing in openapi/things.yaml)",
            r#": "size" isn't described (BigThing in openapi/things.yaml)"#,
        ]
    );
}

#[test]
fn a_discriminator_chooses_the_schema() {
    assert_eq!(wrong("News", json!({"type": "gone", "id": 1})), RIGHT);
    assert_eq!(wrong("News", json!({"type": "added", "thing": {"id": 1, "note": null}})), RIGHT);
    assert_eq!(
        wrong("News", json!({"type": "added", "thing": {"id": 1, "note": null}, "id": 1})),
        [r#": "id" isn't described (News in openapi/things.yaml)"#]
    );
    assert_eq!(
        wrong("News", json!({"type": "moved", "id": 1})),
        [r#": no schema of `oneOf` is for {"id":1,"type":"moved"} (News in openapi/things.yaml)"#]
    );
}

#[test]
fn what_nobody_checks_cant_be_written() {
    let with = |schema: &str| -> String {
        let area = format!("paths: {{}}\ncomponents:\n  schemas:\n    Thing: {schema}\n");
        read(area.leak()).err().unwrap_or_default()
    };
    assert_eq!(with("{type: object, required: [id], properties: {id: {type: integer}}}"), "");
    for (schema, name) in [
        ("{type: object, requird: [id]}", "requird"),
        ("{type: string, minLength: 1}", "minLength"),
        ("{type: strng}", "strng"),
        ("{anyOf: [{type: string}]}", "anyOf"),
    ] {
        let err = with(schema);
        assert!(err.contains("openapi/things.yaml") && err.contains(name), "{schema}: {err}");
    }
    // One name for two schemas.
    let err = with("{type: string}\n    Error: {type: string}");
    assert!(err.contains("openapi/openapi.yaml has the schema Error too"), "{err}");
}

/// A router whose answers are partly not what [`THINGS`] says, checked.
fn things(report: Option<std::path::PathBuf>) -> Router {
    let refused = |status: StatusCode| (status, Json(json!({"code": "not_found", "message": "no such thing"})));
    let thing = move |Path(id): Path<u8>| async move {
        match id {
            1 => Json(json!({"id": 1, "note": null})).into_response(),
            2 => Json(json!({"id": 2, "note": null, "secret": true})).into_response(),
            3 => refused(StatusCode::NOT_FOUND).into_response(),
            4 => refused(StatusCode::ACCEPTED).into_response(),
            5 => "a thing".into_response(),
            _ => StatusCode::NO_CONTENT.into_response(),
        }
    };
    let news = || async {
        // The second event in two pieces, as a network may cut it.
        let pieces = [
            "event: news\ndata: {\"type\":\"gone\",\"id\":1}\n\n: still here\n\nda",
            "ta: {\"type\":\"gone\",\"id\":\"2\"}\n\n",
        ];
        let body = Body::from_stream(futures::stream::iter(pieces.map(Ok::<_, std::io::Error>)));
        ([(header::CONTENT_TYPE, "text/event-stream")], body)
    };
    let list = || async { Json(json!([{"id": 1, "note": 1}, {"id": 2, "note": 2}])) };
    let router = Router::new()
        .route("/api/things", get(list).post(|_: Json<Value>| async { StatusCode::NO_CONTENT }))
        .route("/api/things/{id}", get(thing))
        .route("/api/news", get(news))
        .route("/api/new", post(|| async { StatusCode::NO_CONTENT }));
    let description = read(THINGS).unwrap_or_else(|err| panic!("{err}"));
    let checker: &'static Checker = Box::leak(Box::new(Checker::new(description, report)));
    checker.over(router)
}

/// The answer's status and body, or what the check failed with.
async fn ask(router: &Router, method: Method, uri: &str, body: Option<Value>) -> Result<(u16, String), String> {
    let body = body.map(|body| body.to_string()).unwrap_or_default();
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body))
        .unwrap();
    let router = router.clone();
    let asked = tokio::spawn(async move {
        let response = router.oneshot(request).await.unwrap();
        let status = response.status().as_u16();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 16).await.unwrap();
        (status, String::from_utf8(bytes.to_vec()).unwrap())
    });
    asked.await.map_err(|err| *err.into_panic().downcast::<String>().unwrap())
}

#[tokio::test]
async fn an_answer_that_isnt_as_described_fails_the_test() {
    let router = things(None);
    let get = |uri| ask(&router, Method::GET, uri, None);
    let fails = |text: &str| Err(format!("this isn't as apps/server/openapi describes it:\n{text}"));

    // Right, and as it was: what was read is put back.
    assert_eq!(get("/api/things/1").await, Ok((200, r#"{"id":1,"note":null}"#.into())));
    assert_eq!(get("/api/things/3").await.unwrap().0, 404, "`default`");
    // The router's own refusals.
    assert_eq!(get("/api/things/none").await.unwrap().0, 400);
    assert_eq!(ask(&router, Method::PUT, "/api/things/1", None).await, Ok((405, String::new())));
    assert_eq!(ask(&router, Method::HEAD, "/api/things/2", None).await, Ok((200, String::new())), "no body to check");
    assert_eq!(get("/elsewhere").await.unwrap().0, 404);

    assert_eq!(
        get("/api/things/2").await,
        fails(r#"GET /api/things/{id} 200: "secret" isn't described (Thing in openapi/things.yaml)"#)
    );
    assert_eq!(
        get("/api/things/4").await,
        fails("GET /api/things/{id} 202: the status isn't described (openapi/things.yaml)")
    );
    assert_eq!(
        get("/api/things/5").await,
        fails("GET /api/things/{id} 200: a body of text/plain isn't described (openapi/things.yaml)")
    );
    assert_eq!(
        ask(&router, Method::POST, "/api/new", None).await,
        fails("POST /api/new 204: no file of apps/server/openapi describes it")
    );
    // An event, once it has come whole.
    assert_eq!(
        get("/api/news").await,
        fails("GET /api/news 200 at /id: a string where the type is integer (Gone in openapi/things.yaml)")
    );
}

#[tokio::test]
async fn a_request_the_server_took_is_as_described() {
    let router = things(None);
    let post = |body| ask(&router, Method::POST, "/api/things?token=t", body);
    let fails =
        |text: &str| Err(format!("this isn't as apps/server/openapi describes it:\nPOST /api/things 204 at {text}"));

    // A session's token may be in any address.
    assert_eq!(post(Some(json!({"id": 1, "note": null}))).await, Ok((204, String::new())));
    assert_eq!(
        post(Some(json!({"id": 1, "note": null, "sizes": [{"width": 1, "depth": 1}]}))).await,
        fails(r#"request/sizes/0: "depth" isn't described (Size in openapi/things.yaml)"#)
    );
    assert_eq!(
        ask(&router, Method::POST, "/api/things?kind=a", Some(json!({"id": 1, "note": null}))).await,
        fails(r#"query: "kind" isn't described (openapi/things.yaml)"#)
    );
    // One it refused says nothing about what it takes.
    assert_eq!(ask(&router, Method::GET, "/api/things/3?kind=a", None).await.unwrap().0, 404);
}

#[tokio::test]
async fn the_report_has_each_problem_once() {
    let folder = common::tempdir();
    let router = things(Some(folder.path().to_owned()));
    for uri in ["/api/things", "/api/things?color=red", "/api/things/1", "/api/things/3"] {
        ask(&router, Method::GET, uri, None).await.unwrap();
    }
    let lines = std::fs::read_to_string(folder.path().join("problems.tsv")).unwrap();
    let test = "openapi::the_report_has_each_problem_once";
    let note = "a whole number where the type is string or null (Thing in openapi/things.yaml)";
    let color = r#""color" isn't described (openapi/things.yaml)"#;
    let of_list = |place: &str, text: &str| format!("GET /api/things\t200\t{place}\t{text}\t");
    let found: Vec<&str> = lines.lines().map(|line| line.strip_suffix(test).unwrap_or(line)).collect();
    assert_eq!(found, [of_list("/0/note", note), of_list("query", color)]);
    let checked = std::fs::read_dir(folder.path().join("checked")).unwrap();
    let checked: BTreeSet<String> = checked.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(checked, ["getThing.200", "getThing.404", "listThings.200"].map(String::from).into());
}
