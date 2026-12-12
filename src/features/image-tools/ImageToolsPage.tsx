import { type KeyboardEvent, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { SelectedFile } from "../../bindings";
import { Page } from "../../components/Page";
import { CompressImage } from "./compress/CompressImage";
import { ResizeImage } from "./resize/ResizeImage";
import { ImagesToPdf } from "./to-pdf/ImagesToPdf";

type Tool = "compress" | "resize" | "toPdf";

const TOOLS: { id: Tool; available: boolean }[] = [
  { id: "compress", available: true },
  { id: "resize", available: true },
  { id: "toPdf", available: true },
];

const AVAILABLE = TOOLS.filter((tool) => tool.available).map((tool) => tool.id);

export default function ImageToolsPage() {
  const { t } = useTranslation();
  const idPrefix = useId();
  // `handoff` is a file passed from one tool to the next, e.g. resize → compress.
  const [view, setView] = useState<{ tool: Tool; handoff?: SelectedFile }>({ tool: "compress" });
  const tabId = (tool: Tool) => `${idPrefix}-tab-${tool}`;
  const panelId = `${idPrefix}-panel`;

  // Arrow keys move between tabs (WAI-ARIA tabs pattern).
  const onKeyDown = (e: KeyboardEvent) => {
    const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (!step) return;
    const next = AVAILABLE[(AVAILABLE.indexOf(view.tool) + step + AVAILABLE.length) % AVAILABLE.length];
    if (next) {
      setView({ tool: next });
      document.getElementById(tabId(next))?.focus();
    }
  };

  return (
    <Page title={t("imageTools.title")} description={t("imageTools.description")}>
      <div
        role="tablist"
        aria-label={t("imageTools.title")}
        onKeyDown={onKeyDown}
        className="mb-6 flex gap-1 border-b border-neutral-200 dark:border-neutral-800"
      >
        {TOOLS.map(({ id, available }) => (
          <button
            key={id}
            id={tabId(id)}
            type="button"
            role="tab"
            aria-selected={id === view.tool}
            aria-controls={id === view.tool ? panelId : undefined}
            tabIndex={id === view.tool ? 0 : -1}
            disabled={!available}
            onClick={() => setView({ tool: id })}
            className="-mb-px border-b-2 border-transparent px-3 py-2 text-sm aria-selected:border-blue-600 aria-selected:font-medium disabled:cursor-not-allowed disabled:text-neutral-400"
          >
            {t(`imageTools.tools.${id}`)}
            {!available && <span className="ml-1 text-xs">{t("common.comingSoon")}</span>}
          </button>
        ))}
      </div>
      {/* Only the visible tool is mounted, so a dropped file goes to that tool alone. */}
      <div role="tabpanel" id={panelId} aria-labelledby={tabId(view.tool)}>
        {view.tool === "compress" && <CompressImage key={view.handoff?.path} initialFile={view.handoff} />}
        {view.tool === "resize" && <ResizeImage onCompress={(file) => setView({ tool: "compress", handoff: file })} />}
        {view.tool === "toPdf" && <ImagesToPdf />}
      </div>
    </Page>
  );
}
