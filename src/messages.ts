// Messages between the extension host and the preview webview.
import type { FontResource, ImageResource } from './fontKey';
import type { DisplayList, Fragment, PageUpdate, Placement } from './protocol';
import type { FollowCursorMode } from './followCursor';
import type { OutlineEntry, OutlineViewState } from './outline';

export type ScreenKind = 'starting' | 'compiling' | 'error' | 'noMain' | 'notInstalled' | 'stopped' | 'unsupported';

export interface Action {
  label: string;
  command: string;
  args?: unknown[];
  primary?: boolean;
}

export type PillKind = 'live' | 'busy' | 'ok' | 'warn' | 'error' | 'idle';

export type HostToWebview =
  | { type: 'document'; documentId: string; outlineState?: OutlineViewState }
  | { type: 'outline'; documentId: string; entries: OutlineEntry[]; unavailable?: string }
  | { type: 'screen'; screen: ScreenKind | null; title?: string; message?: string; detail?: string; actions?: Action[] }
  | { type: 'banner'; text: string | null; kind?: 'info' | 'warn' | 'error'; actions?: Action[] }
  | { type: 'status'; text: string; kind: PillKind; tooltip: string }
  | {
      type: 'layout';
      pages: PageUpdate[];
      pagesTotal: number;
      placements: Placement[];
      /** Only changed entries when the ordered paragraph IDs are unchanged. */
      placementDelta?: boolean;
      keepFromRevision: number | null;
      /** Remove obsolete overlays together with their replacement background. */
      dropOverlayIds?: number[];
      /** The background PDF, when some page may need it. */
      pdf: Uint8Array | null;
    }
  | { type: 'paragraph'; parId: number; dl: DisplayList; fragments: Fragment[]; revision: number }
  | { type: 'dropOverlays'; parIds?: number[] }
  | { type: 'resources'; fonts: [string, FontResource][]; images: [string, ImageResource][] }
  | { type: 'reveal'; page: number; x: number; y: number; force: boolean }
  | { type: 'navigate'; direction: 'back' | 'forward' }
  | { type: 'config'; follow: FollowCursorMode; invert: boolean }
  | { type: 'hint'; text: string }
  | { type: 'reset' };

export type WebviewToHost =
  | { type: 'ready' }
  | { type: 'outlineState'; documentId: string; state: OutlineViewState }
  | { type: 'jump'; page: number; x: number; y: number }
  | { type: 'openLink'; url: string }
  | { type: 'command'; command: string; args?: unknown[] }
  | { type: 'setFollow'; value: FollowCursorMode }
  | { type: 'error'; message: string }
  | { type: 'log'; message: string };
