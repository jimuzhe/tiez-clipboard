import { useState } from "react";
import { createRoot } from "react-dom/client";
import VirtualClipboardList from "../../src/features/clipboard/components/VirtualClipboardList";
import type { ClipboardEntry } from "../../src/shared/types";

const PAGE = 30;
// ?rowHeight= lets a test make the first page shorter than the viewport.
const rowHeight = Number(new URLSearchParams(location.search).get("rowHeight") ?? 60);
const makeItems = (count: number) =>
  Array.from({ length: count }, (_, id) => ({ id }) as unknown as ClipboardEntry);

const Harness = () => {
  const [count, setCount] = useState(PAGE);
  return (
    <div style={{ height: "100%" }} data-testid="list" data-count={count}>
      <VirtualClipboardList
        items={makeItems(count)}
        renderItem={(item) => <div style={{ height: rowHeight }}>row {item.id}</div>}
        onLoadMore={() => setCount((c) => c + PAGE)}
        hasMore
        isLoading={false}
        selectedIndex={-1}
        isKeyboardMode={false}
      />
    </div>
  );
};

createRoot(document.getElementById("root")!).render(<Harness />);
