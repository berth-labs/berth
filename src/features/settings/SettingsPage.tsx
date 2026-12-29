import { useRef } from "react";
import { PageToolbar } from "@/components/app/PageHeader";
import { InlineSpinner, LoadingState } from "@/components/app/StateViews";
import { ScrollArea } from "@/components/ui/scroll-area";
import { useSavePreferences } from "@/lib/queries";
import type { AppPreferences, PathOverrides } from "@/lib/types";
import { cn } from "@/lib/utils";
import { useAppStore } from "@/stores/app";
import { AgentsSection } from "./AgentsSection";
import { BackupsSection } from "./BackupsSection";
import { IndexingSection } from "./IndexingSection";
import { LocalIndexSection } from "./LocalIndexSection";
import { AboutSection, AppearanceSection, WriterSection } from "./MiscSections";

const SCROLL_CONTENT_BLOCK = "[&_[data-slot=scroll-area-viewport]>div]:block!";

export function SettingsPage() {
  const preferences = useAppStore((s) => s.preferences);
  const save = useSavePreferences();
  const savingRef = useRef(false);
  const saving = save.isPending;

  const savePatch = (patch: Partial<AppPreferences>) => {
    const current = useAppStore.getState().preferences;
    if (!current || savingRef.current) return;
    savingRef.current = true;
    save.mutate(
      { ...current, ...patch },
      {
        onSettled: () => {
          savingRef.current = false;
        },
      },
    );
  };

  const handlePathOverride = (key: keyof PathOverrides, value: string | null) => {
    const current = useAppStore.getState().preferences;
    if (!current || savingRef.current) return;
    if (current.pathOverrides[key] === value) return;
    savePatch({ pathOverrides: { ...current.pathOverrides, [key]: value } });
  };

  return (
    <div className="flex h-full flex-col">
      <PageToolbar
        title="Settings"
        subtitle="Changes are saved immediately. Everything stays on this Mac."
        actions={
          saving ? (
            <span className="inline-flex items-center gap-1.5 text-[11.5px] text-muted-foreground">
              <InlineSpinner />
              Saving…
            </span>
          ) : undefined
        }
      />
      {!preferences ? (
        <LoadingState label="Loading settings…" className="flex-1" />
      ) : (
        <ScrollArea className={cn("min-h-0 flex-1", SCROLL_CONTENT_BLOCK)}>
          <div className="mx-auto w-full max-w-[760px] space-y-5 px-6 py-4 pb-8">
            <AgentsSection
              preferences={preferences}
              saving={saving}
              onPathOverrideChange={handlePathOverride}
            />
            <IndexingSection preferences={preferences} saving={saving} onUpdate={savePatch} />
            <LocalIndexSection />
            <BackupsSection preferences={preferences} saving={saving} onUpdate={savePatch} />
            <AppearanceSection preferences={preferences} saving={saving} onUpdate={savePatch} />
            <WriterSection />
            <AboutSection />
          </div>
        </ScrollArea>
      )}
    </div>
  );
}
