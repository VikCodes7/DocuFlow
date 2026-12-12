import {
  type Announcements,
  closestCenter,
  DndContext,
  type DragEndEvent,
  KeyboardSensor,
  PointerSensor,
  useSensor,
  useSensors,
} from "@dnd-kit/core";
import {
  SortableContext,
  sortableKeyboardCoordinates,
  useSortable,
  verticalListSortingStrategy,
} from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { useTranslation } from "react-i18next";
import { formatBytes } from "../../../lib/format";
import { previewUrl } from "../../../services/images";
import type { Item } from "./useImagesToPdf";

/**
 * The images in page order. Reorder by dragging the handle (mouse, touch, or
 * keyboard: focus the handle, Space to pick up, arrows to move, Space to
 * drop) or with the up/down buttons.
 */
export function PageList({
  items,
  disabled,
  onMove,
  onRemove,
}: {
  items: Item[];
  disabled: boolean;
  onMove: (from: number, to: number) => void;
  onRemove: (id: string) => void;
}) {
  const { t } = useTranslation();
  const sensors = useSensors(
    // A few pixels of movement before a drag starts, so clicks still work.
    useSensor(PointerSensor, { activationConstraint: { distance: 4 } }),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  );
  const nameOf = (id: string | number) => items.find((it) => it.id === id)?.file.name ?? "";
  const pageOf = (id: string | number) => items.findIndex((it) => it.id === id) + 1;

  // Screen-reader messages while dragging, in the app's language.
  const announcements: Announcements = {
    onDragStart: ({ active }) => t("toPdf.announce.start", { name: nameOf(active.id), page: pageOf(active.id) }),
    onDragOver: ({ active, over }) =>
      over ? t("toPdf.announce.over", { name: nameOf(active.id), page: pageOf(over.id) }) : undefined,
    onDragEnd: ({ active, over }) =>
      over ? t("toPdf.announce.end", { name: nameOf(active.id), page: pageOf(over.id) }) : undefined,
    onDragCancel: ({ active }) => t("toPdf.announce.cancel", { name: nameOf(active.id), page: pageOf(active.id) }),
  };

  const onDragEnd = ({ active, over }: DragEndEvent) => {
    if (!over || active.id === over.id) return;
    onMove(pageOf(active.id) - 1, pageOf(over.id) - 1);
  };

  return (
    <DndContext
      sensors={sensors}
      collisionDetection={closestCenter}
      onDragEnd={onDragEnd}
      accessibility={{
        announcements,
        screenReaderInstructions: { draggable: t("toPdf.announce.instructions") },
      }}
    >
      <SortableContext items={items.map((it) => it.id)} strategy={verticalListSortingStrategy} disabled={disabled}>
        <ol aria-label={t("toPdf.listLabel")} className="space-y-2">
          {items.map((item, index) => (
            <PageRow
              key={item.id}
              item={item}
              index={index}
              last={index === items.length - 1}
              disabled={disabled}
              onMove={onMove}
              onRemove={onRemove}
            />
          ))}
        </ol>
      </SortableContext>
    </DndContext>
  );
}

function PageRow({
  item,
  index,
  last,
  disabled,
  onMove,
  onRemove,
}: {
  item: Item;
  index: number;
  last: boolean;
  disabled: boolean;
  onMove: (from: number, to: number) => void;
  onRemove: (id: string) => void;
}) {
  const { t } = useTranslation();
  const { attributes, listeners, setNodeRef, setActivatorNodeRef, transform, transition, isDragging } = useSortable({
    id: item.id,
    disabled,
  });
  const { file, details } = item;
  const src = previewUrl(details?.previewPath);
  const name = file.name;
  const iconButton =
    "rounded-md p-1.5 text-neutral-600 hover:bg-neutral-100 disabled:opacity-30 dark:text-neutral-300 dark:hover:bg-neutral-800";

  return (
    <li
      ref={setNodeRef}
      style={{ transform: CSS.Transform.toString(transform), transition }}
      className={`flex items-center gap-3 rounded-lg border border-neutral-200 bg-white p-2 dark:border-neutral-800 dark:bg-neutral-950 ${
        isDragging ? "relative z-10 shadow-lg" : ""
      }`}
    >
      <button
        type="button"
        ref={setActivatorNodeRef}
        {...attributes}
        {...listeners}
        disabled={disabled}
        aria-label={t("toPdf.drag", { name })}
        className={`cursor-grab touch-none px-1 text-lg leading-none text-neutral-400 active:cursor-grabbing ${iconButton}`}
      >
        <span aria-hidden="true">⠿</span>
      </button>
      <span className="w-8 shrink-0 text-center text-sm tabular-nums text-neutral-500" aria-hidden="true">
        {index + 1}
      </span>
      {src ? (
        <img src={src} alt="" loading="lazy" className="h-14 w-14 shrink-0 rounded object-contain" />
      ) : (
        <div className="h-14 w-14 shrink-0 animate-pulse rounded bg-neutral-100 dark:bg-neutral-800" />
      )}
      <div className="min-w-0 flex-1">
        <p className="truncate text-sm font-medium" title={name}>
          <span className="sr-only">{t("toPdf.page", { page: index + 1 })}: </span>
          {name}
        </p>
        <p className="text-xs text-neutral-600 dark:text-neutral-400">
          {details
            ? t("toPdf.itemDetails", {
                width: details.info.width,
                height: details.info.height,
                format: t(`formats.${details.info.format}`),
                size: formatBytes(t, details.sizeBytes),
              })
            : t("toPdf.reading")}
        </p>
      </div>
      <button
        type="button"
        className={iconButton}
        disabled={disabled || index === 0}
        onClick={() => onMove(index, index - 1)}
        aria-label={t("toPdf.moveUp", { name })}
      >
        <span aria-hidden="true">↑</span>
      </button>
      <button
        type="button"
        className={iconButton}
        disabled={disabled || last}
        onClick={() => onMove(index, index + 1)}
        aria-label={t("toPdf.moveDown", { name })}
      >
        <span aria-hidden="true">↓</span>
      </button>
      <button
        type="button"
        className={iconButton}
        disabled={disabled}
        onClick={() => onRemove(item.id)}
        aria-label={t("toPdf.remove", { name })}
      >
        <span aria-hidden="true">✕</span>
      </button>
    </li>
  );
}
