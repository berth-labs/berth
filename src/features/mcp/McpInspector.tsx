import { useState } from "react";
import { ChevronDown, ChevronRight, Download, Loader2, MousePointerClick } from "lucide-react";
import { BadgePill, Callout } from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import {
  DetailItem,
  InspectorBody,
  InspectorFrame,
  InspectorHeader,
  InspectorPlaceholder,
  InspectorSection,
  MonoBox,
} from "@/features/catalog/CatalogControls";
import { HarnessChip, HarnessChips } from "@/features/catalog/HarnessMatrix";
import { MaskedConfigBlock } from "@/features/catalog/MaskedConfigBlock";
import { plural } from "@/lib/format";
import type { McpServerView, McpVariantView, UnmanagedMcpView } from "@/lib/types";
import { ScopeBadge, TransportBadge } from "./McpBits";
import { enabledHarnesses } from "./mcp-utils";

export type McpInspectorSelection =
  | { kind: "managed"; server: McpServerView }
  | { kind: "unmanaged"; server: UnmanagedMcpView };

export function McpInspector({
  selection,
  onClose,
  onImport,
  importingNames,
}: {
  selection: McpInspectorSelection | null;
  onClose: () => void;
  onImport: (name: string) => void;
  importingNames: Set<string>;
}) {
  if (!selection) {
    return (
      <InspectorPlaceholder
        icon={MousePointerClick}
        title="No server selected"
        message="Select a server to inspect its masked configuration, scopes, and per-harness variants."
      />
    );
  }
  if (selection.kind === "managed") {
    return <ManagedServerInspector server={selection.server} onClose={onClose} />;
  }
  return (
    <UnmanagedServerInspector
      server={selection.server}
      onClose={onClose}
      onImport={onImport}
      importing={importingNames.has(selection.server.name)}
    />
  );
}

function ManagedServerInspector({ server, onClose }: { server: McpServerView; onClose: () => void }) {
  const enabled = enabledHarnesses(server);
  return (
    <InspectorFrame label="MCP server details">
      <InspectorHeader
        title={server.name}
        onClose={onClose}
        badges={
          <>
            <TransportBadge transport={server.transport} />
            <BadgePill tone="neutral">Managed</BadgePill>
            {server.required ? <BadgePill tone="info">Required</BadgePill> : null}
            {server.variants.length > 0 ? (
              <BadgePill tone="warning">{plural(server.variants.length, "variant")}</BadgePill>
            ) : null}
          </>
        }
      />
      <InspectorBody>
        <InspectorSection title="Connection">
          <div className="space-y-2">
            <DetailItem label="Preview">
              <span className="font-mono text-[11.5px] break-all selectable">{server.preview}</span>
            </DetailItem>
            {server.command ? (
              <DetailItem label="Command">
                <MonoBox>{server.command}</MonoBox>
              </DetailItem>
            ) : null}
            {server.url ? (
              <DetailItem label="URL">
                <MonoBox>{server.url}</MonoBox>
              </DetailItem>
            ) : null}
          </div>
        </InspectorSection>

        <InspectorSection title="Masked configuration">
          <MaskedConfigBlock
            config={server.maskedConfig}
            ariaLabel={`Masked configuration for ${server.name}`}
          />
        </InspectorSection>

        <InspectorSection
          title="Enabled harnesses"
          action={
            <span className="font-mono text-[10.5px] tabular-nums text-muted-foreground">
              {enabled.length} of 6
            </span>
          }
        >
          {enabled.length === 0 ? (
            <p className="text-[12px] text-muted-foreground">Not enabled in any harness.</p>
          ) : (
            <HarnessChips harnesses={enabled} short={false} />
          )}
        </InspectorSection>

        <InspectorSection
          title="Harness variants"
          action={
            server.variants.length > 0 ? (
              <span className="font-mono text-[10.5px] tabular-nums text-muted-foreground">
                {server.variants.length}
              </span>
            ) : undefined
          }
        >
          {server.variants.length === 0 ? (
            <p className="text-[12px] leading-relaxed text-muted-foreground">
              No per-harness overrides. Every harness uses the configuration above.
            </p>
          ) : (
            <div className="space-y-1.5">
              {server.variants.map((variant, index) => (
                <VariantCollapsible
                  key={`${variant.harness}:${variant.scope}:${variant.projectPath ?? "global"}:${index}`}
                  variant={variant}
                  defaultOpen={server.variants.length === 1}
                />
              ))}
            </div>
          )}
        </InspectorSection>
      </InspectorBody>
    </InspectorFrame>
  );
}

function VariantCollapsible({ variant, defaultOpen }: { variant: McpVariantView; defaultOpen: boolean }) {
  const [open, setOpen] = useState(defaultOpen);
  return (
    <Collapsible open={open} onOpenChange={setOpen} className="rounded-md border border-border/70 bg-card/70">
      <CollapsibleTrigger asChild>
        <button
          type="button"
          aria-expanded={open}
          className="flex w-full items-center gap-1.5 rounded-md px-2 py-1.5 text-left outline-none hover:bg-muted/40 focus-visible:ring-2 focus-visible:ring-ring/40"
        >
          {open ? (
            <ChevronDown className="size-3.5 shrink-0 text-muted-foreground" />
          ) : (
            <ChevronRight className="size-3.5 shrink-0 text-muted-foreground" />
          )}
          <HarnessChip harness={variant.harness} short={false} className="border-transparent bg-transparent px-0" />
          <ScopeBadge scope={variant} className="ml-auto" />
        </button>
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="border-t border-border/60 p-2">
          <MaskedConfigBlock
            config={variant.maskedConfig}
            compact
            ariaLabel={`Masked configuration for ${variant.harness}`}
          />
        </div>
      </CollapsibleContent>
    </Collapsible>
  );
}

function UnmanagedServerInspector({
  server,
  onClose,
  onImport,
  importing,
}: {
  server: UnmanagedMcpView;
  onClose: () => void;
  onImport: (name: string) => void;
  importing: boolean;
}) {
  return (
    <InspectorFrame label="MCP server details">
      <InspectorHeader
        title={server.name}
        onClose={onClose}
        badges={
          <>
            <TransportBadge transport={server.transport} />
            <BadgePill tone="warning">Unmanaged</BadgePill>
          </>
        }
      />
      <InspectorBody>
        {server.hasVariants ? (
          <Callout tone="warning" title="Config differs by harness">
            Copies found in harness files are not identical. Importing uses the primary configuration and enables
            the server only for harnesses where it was found.
          </Callout>
        ) : null}

        <InspectorSection title="Connection">
          <div className="space-y-2">
            <DetailItem label="Preview">
              <span className="font-mono text-[11.5px] break-all selectable">{server.preview}</span>
            </DetailItem>
            {server.command ? (
              <DetailItem label="Command">
                <MonoBox>{server.command}</MonoBox>
              </DetailItem>
            ) : null}
            {server.url ? (
              <DetailItem label="URL">
                <MonoBox>{server.url}</MonoBox>
              </DetailItem>
            ) : null}
          </div>
        </InspectorSection>

        <InspectorSection title="Found in harnesses">
          <HarnessChips harnesses={server.harnesses} short={false} />
        </InspectorSection>

        <InspectorSection
          title="Scopes"
          action={
            <span className="font-mono text-[10.5px] tabular-nums text-muted-foreground">
              {plural(server.scopes.length, "scope")}
            </span>
          }
        >
          <ul className="space-y-1.5">
            {server.scopes.map((scope, index) => (
              <li
                key={`${scope.harness}:${scope.scope}:${scope.projectPath ?? "global"}:${index}`}
                className="rounded-md border border-border/70 bg-card/75 px-2 py-1.5"
              >
                <div className="flex items-center gap-1.5">
                  <HarnessChip harness={scope.harness} short />
                  <ScopeBadge scope={scope} />
                </div>
                {scope.scope === "project" && scope.projectPath ? (
                  <div className="mt-1 font-mono text-[10.5px] break-all text-muted-foreground selectable">
                    {scope.projectPath}
                  </div>
                ) : null}
              </li>
            ))}
          </ul>
        </InspectorSection>

        <InspectorSection title="Masked configuration">
          <MaskedConfigBlock
            config={server.maskedConfig}
            ariaLabel={`Masked configuration for ${server.name}`}
          />
        </InspectorSection>

        <Button
          className="w-full"
          size="sm"
          disabled={importing}
          onClick={() => onImport(server.name)}
        >
          {importing ? <Loader2 className="size-3.5 animate-spin" /> : <Download className="size-3.5" />}
          {importing ? "Importing…" : "Import"}
        </Button>
      </InspectorBody>
    </InspectorFrame>
  );
}
