import React, { useRef, useImperativeHandle, useCallback, useMemo } from 'react';
import { Virtuoso, VirtuosoHandle } from 'react-virtuoso';
import type { ListRange } from 'react-virtuoso';
import type { ClipboardEntry } from "../../../shared/types";
import type { VirtualClipboardListHandle, VirtualClipboardListProps } from "../types";

type VirtuosoListContext = {
    header?: React.ReactNode;
    hasMore: boolean;
    isLoading: boolean;
    onLoadMore?: () => void;
};

const ListHeader = ({ context }: { context?: VirtuosoListContext }) => {
    const header = context?.header;
    return header ? <div className="list-header">{header}</div> : null;
};

const ListFooter = ({ context }: { context?: VirtuosoListContext }) => {
    if (!context) return null;
    const { isLoading, hasMore } = context;
    if (!isLoading && !hasMore) return null;

    return (
        <div style={{
            padding: '20px',
            textAlign: 'center',
            opacity: 0.6,
            fontSize: '12px',
            color: 'var(--text-secondary)'
        }}>
            {isLoading ? '加载中...' : (
                <button type="button" className="btn-icon" style={{ display: "inline-flex" }} onClick={context.onLoadMore}>
                    加载更多...
                </button>
            )}
        </div>
    );
};

const VirtualClipboardList = React.forwardRef<VirtualClipboardListHandle, VirtualClipboardListProps>(
    (props, ref) => {
        const {
            items,
            renderItem,
            onLoadMore,
            hasMore,
            isLoading,
            selectedIndex,
            isKeyboardMode,
            onScroll,
            compactMode,
            header
        } = props;

        const virtuosoRef = useRef<VirtuosoHandle>(null);
        const visibleRangeRef = useRef<ListRange | null>(null);
        const scrollIntentRef = useRef(false);
        const previousScrollTopRef = useRef(0);
        const previousSelectionRef = useRef(selectedIndex);

        React.useEffect(() => {
            if (isLoading) scrollIntentRef.current = false;
        }, [isLoading]);
        useImperativeHandle(ref, () => ({
            scrollToItem: (index: number) => {
                virtuosoRef.current?.scrollIntoView({
                    index,
                    behavior: 'smooth',
                    align: 'center',
                });
            },
            scrollToTop: () => {
                virtuosoRef.current?.scrollTo({
                    top: 0,
                    behavior: 'auto'
                });
            },
            resetAfterIndex: (_index: number) => {
                // Not needed with Virtuoso as it handles dynamic heights automatically
            }
        }));

        // Keep keyboard selection visible even when the item is only in overscan
        React.useEffect(() => {
            const previousIndex = previousSelectionRef.current;
            previousSelectionRef.current = selectedIndex;
            if (!isKeyboardMode || selectedIndex < 0) return;
            if (selectedIndex > previousIndex) scrollIntentRef.current = true;

            const range = visibleRangeRef.current;
            const edgeBuffer = 1;

            if (!range) {
                virtuosoRef.current?.scrollToIndex({
                    index: selectedIndex,
                    behavior: 'auto',
                    align: 'center',
                });
                return;
            }

            if (selectedIndex < range.startIndex + edgeBuffer) {
                virtuosoRef.current?.scrollToIndex({
                    index: selectedIndex,
                    behavior: 'auto',
                    align: 'start',
                });
                return;
            }

            if (selectedIndex > range.endIndex - edgeBuffer) {
                virtuosoRef.current?.scrollToIndex({
                    index: selectedIndex,
                    behavior: 'auto',
                    align: 'end',
                });
            }
        }, [selectedIndex, isKeyboardMode]);


        // Handle scroll events
        const handleScroll = useCallback((scrollTop: number) => {
            onScroll?.(scrollTop);
        }, [onScroll]);

        const loadNextPage = useCallback(() => {
            scrollIntentRef.current = false;
            if (hasMore && !isLoading) onLoadMore?.();
        }, [hasMore, isLoading, onLoadMore]);

        const handleRangeChanged = useCallback((range: ListRange) => {
            visibleRangeRef.current = range;
        }, []);

        // Memoized item renderer for Virtuoso
        const itemContent = useCallback((index: number, item: ClipboardEntry) => {
            return (
                <div style={{ paddingBottom: compactMode ? 2 : 4 }}>
                    {renderItem(item, index, index === 0)}
                </div>
            );
        }, [renderItem, compactMode]);

        const components = useMemo(() => ({
            Header: ListHeader,
            Footer: ListFooter
        }), []);

        const context = useMemo(() => ({
            header,
            hasMore,
            isLoading,
            onLoadMore: loadNextPage
        }), [header, hasMore, isLoading, loadNextPage]);

        return (
            <div
                className="virtual-list-wrapper"
                style={{ height: '100%', width: '100%' }}
                onWheelCapture={(event) => {
                    scrollIntentRef.current = !isLoading && event.deltaY > 0;
                }}
                onTouchMoveCapture={() => { scrollIntentRef.current = !isLoading; }}
                onPointerDownCapture={(event) => {
                    // Scrollbar drags target the scroller itself, rather than a card.
                    if ((event.target as HTMLElement).hasAttribute('data-virtuoso-scroller')) {
                        scrollIntentRef.current = !isLoading;
                    }
                }}
                onKeyDownCapture={(event) => {
                    if (['ArrowDown', 'PageDown', 'End', ' '].includes(event.key)) {
                        scrollIntentRef.current = !isLoading;
                    }
                }}
            >
                <Virtuoso
                    ref={virtuosoRef}
                    data={items}
                    itemContent={itemContent}
                    components={components}
                    context={context}
                    style={{ height: '100%' }}
                    onScroll={(e) => {
                        const scroller = e.currentTarget as HTMLElement;
                        const scrollingDown = scroller.scrollTop > previousScrollTopRef.current;
                        previousScrollTopRef.current = scroller.scrollTop;
                        handleScroll(scroller.scrollTop);
                        // Mounting, measuring, revealing and resizing the list can all emit
                        // scroll/end callbacks. Only a user's downward scroll may append a page.
                        if (scrollIntentRef.current && scrollingDown && scroller.clientHeight > 0
                            && scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 200) {
                            loadNextPage();
                        }
                    }}
                    rangeChanged={handleRangeChanged}
                    overscan={200} // Pre-render 200px of content for smoother scrolling
                />
            </div>
        );
    }
);

VirtualClipboardList.displayName = 'VirtualClipboardList';

export { VirtualClipboardList };
export default VirtualClipboardList;


