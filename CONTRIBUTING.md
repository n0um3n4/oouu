# Contributing

This is a proposed framework and executable specification scaffold. Read [the roadmap](docs/ROADMAP.md), [architecture](docs/ARCHITECTURE.md), and [developer workflow](docs/DEVELOPER_WORKFLOW.md).

Choose a stable user-story ID and make its acceptance criteria concrete before implementation. Keep each change focused, add tests for material behavior, and update relevant contracts/RFCs/ADRs when a decision changes. Use synthetic fixtures. Do not commit model weights, imported documents, customer databases, credentials, or private traces.

Run `make check`, `make demo`, and `make coverage` for changes to the specification harness. Report unavailable tools and unexecuted tests. For future runtime changes, also run the component's actual language, integration, and risk-specific gates. Never substitute mocked inference for model-quality evidence or an HTTP-success response for a verified external outcome.

Before a consumer release, pin transitive dependencies and image/action revisions, establish a security contact, and verify every advertised OS/model/backend configuration. These governance tasks remain in the backlog; this package does not invent an existing organization or production support team.
