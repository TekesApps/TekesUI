# `tekes-ui-a2ui`

Optional **A2UI v1.0** protocol adapter layered strictly on top of [`tekes-ui-dynamic`](../tekes-ui-dynamic).

- Implements all 6 Agent → Renderer envelopes (`createSurface`, `updateComponents`, `updateDataModel`, `deleteSurface`, `callRendererFunction`, `agentFunctionResponse`).
- Implements all 4 Renderer → Agent envelopes (`action`, `callAgentFunction`, `rendererFunctionResponse`, `error`).
- Implements `a2uiRendererCapabilities`, `agent_capabilities`, `a2uiRendererDataModel`, and 5 `metadata.extensions` scopes.
- Normalizes A2UI v1.0 syntax (`@index`, `updateDataModel` explicit `null` → `DataOp::Delete`, `@accessibility`, `@metadata`, `allowedCallers`/`requiresUserActivation`) into protocol-agnostic `tekes-ui-dynamic` primitives.
- Enforces honest partial-capability negotiation (`BASIC_CORE_V1_CATALOG_ID` by default; never advertises the official Basic Catalog ID unless explicitly enabled after full verification).
- Includes all 14 official error codes, Strict/Relaxed validation, UAX #31 identifier checks, single-`@` directive & `@@` escaping rules, external `$ref` lockdown, the A2UI v1.0 portable regex dialect with 4 static ReDoS guards, all 14 Basic Catalog v1.0 functions, and Block-Never-Clean-Up media/navigation URL policies.

## Choosing a native catalog

Both TekesUI catalogs use A2UI protocol version `1.0`. Each assembly registers 15 native components and 14 functions. Register and advertise only the catalog IDs the host can render.

- `assemble_basic_core_v1` keeps the original `BASIC_CORE_V1_CATALOG_ID` contract with at most one weighted child.
- `assemble_basic_core_v2` opts into `BASIC_CORE_V2_CATALOG_ID`. A Row or Column can divide its remaining space among multiple children with positive weights. It also accepts `spaceAround`, `spaceEvenly`, and `stretch` for `justify`. Pass the same configuration, quota, and host ports used by the v1 constructor.

The `h1`, `h2`, and `h3` text variants are TekesUI extensions. Neither catalog implements the full official Basic Catalog. Password inputs are rejected until secure masking is supported.

The [consumer example](../../examples/a2ui-consumer) selects v2 for `--native --scene layout` on macOS. Edit the second field and press the button to exchange the column widths without clearing the draft. See the [design and acceptance record](../../docs/design/dynamic-ui.md) for the complete scope.

MCP extensions, MCP Apps, and network transport remain outside this crate.
