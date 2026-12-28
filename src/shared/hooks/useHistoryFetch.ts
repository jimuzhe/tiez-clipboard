import { useCallback, useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Dispatch, SetStateAction } from "react";
import type { ClipboardEntry } from "../types";

interface HistoryPage {
  items: ClipboardEntry[];
  db_offset: number;
  session_offset: number;
  has_more: boolean;
}

interface UseHistoryFetchOptions {
  debouncedSearch: string;
  typeFilter: string | null;
  pageSize: number;
  setHistory: Dispatch<SetStateAction<ClipboardEntry[]>>;
  setHasMore: Dispatch<SetStateAction<boolean>>;
  setIsLoadingMore: Dispatch<SetStateAction<boolean>>;
}

export const useHistoryFetch = ({
  debouncedSearch,
  typeFilter,
  pageSize,
  setHistory,
  setHasMore,
  setIsLoadingMore
}: UseHistoryFetchOptions) => {
  const generationRef = useRef(0);
  const loadingRef = useRef(false);
  const hasMoreRef = useRef(true);
  const cursorRef = useRef({ db_offset: 0, session_offset: 0 });

  // Invalidate responses as soon as the query changes, before its reset is started.
  useEffect(() => {
    generationRef.current += 1;
    loadingRef.current = false;
    return () => { generationRef.current += 1; };
  }, [debouncedSearch, typeFilter]);

  const fetchHistory = useCallback(async (reset = false) => {
    if (!reset && (loadingRef.current || !hasMoreRef.current)) return;
    const generation = reset ? ++generationRef.current : generationRef.current;
    if (reset) {
      cursorRef.current = { db_offset: 0, session_offset: 0 };
      hasMoreRef.current = true;
      setHasMore(true);
      setHistory([]);
    }
    loadingRef.current = true;
    setIsLoadingMore(true);
    let cursor = cursorRef.current;
    try {
      // A sparse search may need several bounded scans to fill a visible page.
      // Yield between backend requests and stop immediately when the query changes.
      let page: HistoryPage;
      do {
        page = await invoke<HistoryPage>("get_clipboard_history_page", {
          limit: pageSize,
          dbOffset: cursor.db_offset,
          sessionOffset: cursor.session_offset,
          contentType: typeFilter,
          searchTerm: debouncedSearch.replace(/^tag:/, "")
        });
        if (generation !== generationRef.current) return;
        cursor = { db_offset: page.db_offset, session_offset: page.session_offset };
      } while (page.items.length === 0 && page.has_more);

      cursorRef.current = cursor;
      hasMoreRef.current = page.has_more;
      setHasMore(page.has_more);
      setHistory(prev => {
        if (reset) return page.items;
        const ids = new Set(prev.map(item => item.id));
        return [...prev, ...page.items.filter(item => !ids.has(item.id))];
      });
    } catch (err) {
      if (generation !== generationRef.current) return;
      // Keep the cursor available for retry after a failed request.
      console.error("无法获取历史记录", err);
    } finally {
      if (generation === generationRef.current) {
        loadingRef.current = false;
        setIsLoadingMore(false);
      }
    }
  }, [debouncedSearch, typeFilter, pageSize, setHistory, setHasMore, setIsLoadingMore]);

  const loadMoreHistory = useCallback(() => fetchHistory(false), [fetchHistory]);
  return { fetchHistory, loadMoreHistory };
};
