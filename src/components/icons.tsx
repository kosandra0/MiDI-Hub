// Line icons drawn for MIDI Hub on a 24 px grid. Decorative: the buttons that
// use them carry their own names.
const PATHS: Record<string, string> = {
  Dashboard: "M4 11.5 12 5l8 6.5M6.5 10v9h11v-9",
  "Virtual Ports": "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18ZM8 13h.01M12 8.5h.01M16 13h.01",
  Routing: "M4 12h5c3.5 0 3.5-6 7-6h4M9 12c3.5 0 3.5 6 7 6h4M4 12h.01",
  Mapping: "M5 8h12m0 0-3-3m3 3-3 3M19 16H7m0 0 3 3m-3-3 3-3",
  Filters: "M4 6h16l-6 7v5l-4 2v-7L4 6Z",
  Monitor: "M3 12h4l2.5-7 5 14 2.5-7h4",
  Processing: "M8 5v14l11-7L8 5Z",
  Profiles: "m12 4 9 4.5-9 4.5-9-4.5L12 4Zm-9 8.5 9 4.5 9-4.5M3 16.5 12 21l9-4.5",
  Diagnostics: "M10.5 17a6.5 6.5 0 1 0 0-13 6.5 6.5 0 0 0 0 13ZM15.5 15.500 20 20",
  Settings: "M4 7h9m4 0h3M4 17h3m4 0h9M15 9.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5ZM9 19.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5Z",
  Updates: "M12 3v3m0 12v3M3 12h3m12 0h3M12 8l1.2 2.8L16 12l-2.8 1.2L12 16l-1.2-2.8L8 12l2.8-1.2L12 8Z",
  Collapse: "M5 5h14v14H5V5Zm5 0v14m5-10-3 3 3 3",
  Expand: "M5 5h14v14H5V5Zm5 0v14m3-10 3 3-3 3",
};

export function Icon({ name }: { name: string }) {
  return (
    <svg className="icon" viewBox="0 0 24 24" aria-hidden="true" focusable="false">
      <path d={PATHS[name]} />
    </svg>
  );
}
