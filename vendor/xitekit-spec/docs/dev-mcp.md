# Development MCP server

A coding agent working on an application built with xitekit can ask a local MCP server about the installed versions and the application itself. The contract is D248 in [decisions.md](decisions.md); the tool list is [`fixtures/dev-mcp/valid/xitekit.json`](../fixtures/dev-mcp/valid/xitekit.json).

| Tool | Answers |
| --- | --- |
| `search-docs`, `read-doc` | the docs of the installed spec, backend and renderer |
| `list-pages` | the routes that answer Xitekit pages |
| `describe-page` | each declared element, the ability that guards it and whether a given user receives it |
| `page-schema` | the payload a given user receives, with every value redacted |
| `doctor` | contract and security findings with stable codes |

The server is for development only. It runs over stdio from a console command, answers only when the application turns it on (`XITEKIT_DEV_MCP=true`) and its environment is `local` or `testing`, never writes, and never answers a record value, a secret or a token: `page-schema` keeps only the members named in the allowlist [`keys.json`](../fixtures/dev-mcp/defs/redaction/valid/keys.json), and `check:vectors` checks every access case's page payloads for seed values that survive. Free text an application builds from records into labels or titles can still pass; D248 lists the limits.

How to turn it on and register it with an agent is in each backend's coding-agents guide.
