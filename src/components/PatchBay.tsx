import type { ReactNode } from "react";
import type { EndpointRef, Route, RouteStatus } from "../app/types";

/**
 * Routes drawn as a patch bay: each source on the left, a cable to every
 * destination. The cables are decoration; the list carries the information.
 */
export function PatchBay({ routes, status, playing, compact, children }: {
  routes: Route[];
  status: Map<string, RouteStatus>;
  /** Ids of the inputs sounding a note right now. */
  playing?: Set<string>;
  /** Lower rows, for overviews. */
  compact?: boolean;
  children: (route: Route, status: RouteStatus | undefined) => ReactNode;
}) {
  const groups = new Map<string, { source: EndpointRef; routes: Route[] }>();
  for (const route of routes) {
    const group = groups.get(route.source.id) ?? { source: route.source, routes: [] };
    group.routes.push(route);
    groups.set(route.source.id, group);
  }
  return (
    <div className={compact ? "bays compact" : "bays"}>
      {[...groups.values()].map(({ source, routes: list }) => {
        const sounding = playing?.has(source.id) ?? false;
        return (
          <div className="bay" key={source.id}>
            <div className={sounding ? "bay-source hit" : "bay-source"}>
              <strong>{source.name}</strong>
              <span className="muted">{list.length === 1 ? "1 destination" : `${list.length} destinations`}</span>
            </div>
            <ul className="links" aria-label={`Routes from ${source.name}`}>
              {list.map((route, index) => {
                const s = status.get(route.id);
                const live = s?.state === "active";
                // The shared trunk is lit as far down as a forwarding route needs it.
                const feeds = list.slice(index).some((r) => status.get(r.id)?.state === "active");
                const classes = ["link", feeds && "feeds", live && "live", live && sounding && "hit"].filter(Boolean).join(" ");
                return (
                  <li key={route.id} className={classes}>
                    {index === 0 && <span className="lead" aria-hidden="true" />}
                    <span className="cable" aria-hidden="true" />
                    {children(route, s)}
                  </li>
                );
              })}
            </ul>
          </div>
        );
      })}
    </div>
  );
}
