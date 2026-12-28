/**
 * A small inline SVG icon set for the desktop UI. The product asks for an icon system
 * instead of emoji: every glyph here is a stroke path, inherits `currentColor`, and is
 * `aria-hidden` by default so it never doubles up the accessible text.
 */

export type IconName =
  | 'heart'
  | 'info'
  | 'check'
  | 'x'
  | 'circle'
  | 'plus'
  | 'chevronUp'
  | 'chevronDown'
  | 'download'
  | 'refresh'
  | 'alert'
  | 'folder'
  | 'file'
  | 'star'
  | 'coin'
  | 'card'
  | 'globe'
  | 'link'
  | 'play'
  | 'skipBack'
  | 'skipForward'
  | 'repeat'
  | 'copy'
  | 'music'
  | 'swap';

const PATHS: Record<IconName, string> = {
  heart:
    'M20.84 4.61a5.5 5.5 0 0 0-7.78 0L12 5.67l-1.06-1.06a5.5 5.5 0 0 0-7.78 7.78l1.06 1.06L12 21.23l7.78-7.78 1.06-1.06a5.5 5.5 0 0 0 0-7.78z',
  info:
    'M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20zM12 16v-4M12 8v.01',
  check: 'M20 6 9 17l-5-5',
  x: 'M18 6 6 18M6 6l12 12',
  circle: 'M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20z',
  plus: 'M5 12h14M12 5v14',
  chevronUp: 'M6 15l6-6 6 6',
  chevronDown: 'M6 9l6 6 6-6',
  download:
    'M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4M7 10l5 5 5-5M12 15V3',
  refresh: 'M23 4v6h-6M20.49 15a9 9 0 1 1-2.12-9.36L23 10',
  alert: 'M10.29 3.86 1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L5.71 3.86a2 2 0 0 0-3.42 0zM12 9v4M12 17h.01',
  folder: 'M3 9l9-7 9 7v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z',
  file: 'M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8zM14 2v6h6',
  star: 'M12 2l2.9 6.26 6.6.68-4.8 4.5 1.4 6.47L12 16.9 5.9 20.6l1.4-6.47-4.8-4.5 6.6-.68z',
  coin: 'M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20zM12 6v6M12 18h.01',
  card: 'M2 5h20v14H2zM2 10h20',
  globe: 'M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20zM2 12h20',
  link: 'M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71',
  play: 'M8 5v14l11-7z',
  skipBack: 'M6 18V6h2.8v6.2c3-1.2 5.1-3.1 6.2-6L18 6v12h-2.8v-6.2c-1.1 2.9-3.2 4.8-6.2 6V6H6z',
  skipForward: 'M6 6h2.8v6.2c-3-1.2-5.1-3.1-6.2-6L6 6v12h2.8v-6.2c1.1 2.9 3.2 4.8 6.2 6V6h-2.8z',
  repeat: 'M7 7h10v3l-3 3 3 3H5v-3l3-3-3-3z',
  copy: 'M16 1H4v14h2v-8h10zM20 5h-8v14h2z',
  music: 'M9 18V5l12-2v13',
  swap: 'M16 3h5v2M21 8l-5 5-5-5M8 21H3v-2M3 16l5-5 5 5',
};

interface Props {
  name: IconName;
  size?: number;
  className?: string;
  title?: string;
}

export function Icon({ name, size = 14, className, title }: Props) {
  return (
    <svg
      className={className}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden={title ? undefined : true}
      role={title ? 'img' : undefined}
      focusable="false"
    >
      <path d={PATHS[name]} />
    </svg>
  );
}
