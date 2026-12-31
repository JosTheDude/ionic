import { clock, duration, hourOfDay, localHour } from "./days.ts";
import { SLICES_PER_HOUR } from "./masks.ts";
import { type Lane, type MergedHour, projectTotals, type Run, runs, totals } from "./merge.ts";

/**
 * The two lanes. Everything is placed in percent, so one SVG fits any width
 * and needs no inline styles, which the content security policy forbids.
 */

interface Range {
  from: number;
  to: number;
  tz: string;
}

const LAYOUT = {
  // Lane tops and heights in pixels. `axis` leaves room for clock labels.
  large: { you: 12, agent: 64, height: 44, total: 120, axis: 144 },
  small: { you: 0, agent: 12, height: 8, total: 20, axis: 20 },
};

const pct = (value: number) => `${Math.round(value * 1000) / 1000}%`;

/** Pattern shared by every timeline on the page. Rendered once, by the layout. */
export const Patterns = () => (
  <svg class="defs" width="0" height="0" aria-hidden="true">
    <defs>
      <pattern id="dither" width="4" height="4" patternUnits="userSpaceOnUse">
        <rect class="dither-ground" width="4" height="4" />
        <path class="dither-ink" d="M0 0h2v2H0zM2 2h2v2H2z" />
      </pattern>
      {/* Reviewing: three quarters ink, so it reads as nearly solid. */}
      <pattern id="dither-dense" width="4" height="4" patternUnits="userSpaceOnUse">
        <rect class="run you" width="4" height="4" />
        <path class="dither-ground" d="M0 0h2v2H0z" />
      </pattern>
      <pattern id="overprint" width="4" height="4" patternUnits="userSpaceOnUse">
        <rect class="run you" width="4" height="4" />
        <rect class="dither-ink" width="2" height="2" />
      </pattern>
    </defs>
  </svg>
);

/** A small sample of a lane, used as the legend beside totals. */
export const Swatch = ({ lane }: { lane: Lane }) => (
  <svg class="swatch" width="12" height="12" aria-hidden="true">
    <rect class={`run ${lane}`} width="12" height="12" fill={lane === "agent" ? "url(#dither)" : undefined} />
  </svg>
);

// Allow 80px between ticks for the left-aligned first time and centred neighbours.
// Keep the last label at least half that distance from the right edge.
export function clockClass(index: number, span: number) {
  const classes = ["clock", "axis-time"];
  for (const capacity of [2, 4, 6, 8, 12]) {
    const step = Math.ceil(span / capacity);
    if (index % step === 0 && span - index >= span / (2 * capacity)) {
      classes.push(`fit-${capacity}`);
    }
  }
  return classes.join(" ");
}

function ticks({ from, to, tz }: Range) {
  const span = (to - from) / SLICES_PER_HOUR;
  const found = [];
  const offset = localHour(from, tz) % 1;
  const first = from + (offset === 0 ? 0 : Math.round((1 - offset) * SLICES_PER_HOUR));
  for (let slice = first; slice < to; slice += SLICES_PER_HOUR) {
    const hour = Math.floor(localHour(slice, tz));
    found.push({
      x: ((slice - from) / (to - from)) * 100,
      label: `${String(hour).padStart(2, "0")}:00`,
      classes: clockClass(found.length, span),
    });
  }
  return found;
}

interface LanesProps extends Range {
  hours: MergedHour[];
  size: "large" | "small";
  /** Limit both lanes to one project. */
  project?: string;
  /** Splits your lane by project and names each block. */
  names?: Map<string, string>;
  /** Slice to mark as the present. */
  now?: number;
  axis?: boolean;
  animate?: boolean;
  label?: string;
}

export function Lanes({ hours, from, to, tz, size, project, names, now, axis, animate, label }: LanesProps) {
  const at = LAYOUT[size];
  const span = to - from;
  // Gaps thinner than about a pixel and a half are drawn closed.
  const gap = Math.ceil((span / 900) * 1.5);
  const block = (run: Run, lane: Lane, name: string) => (
    <rect
      class={`run ${lane}`}
      x={pct(((run.start - from) / span) * 100)}
      y={at[lane]}
      width={pct(Math.max(((run.end - run.start) / span) * 100, 0.2))}
      height={at.height}
      fill={lane === "agent" ? "url(#dither)" : undefined}
      data-tip={size === "large" ? `${clock(run.start, tz)} to ${clock(run.end, tz)}, ${name}` : undefined}
    />
  );
  const yours = names
    ? [...names].flatMap(([id, name]) => runs(hours, from, to, "you", gap, id).map((run) => ({ run, name })))
    : runs(hours, from, to, "you", gap, project).map((run) => ({ run, name: "" }));
  const agents = runs(hours, from, to, "agent", gap, project);

  return (
    <svg
      class={`lanes ${size}`}
      width="100%"
      height={axis ? at.axis : at.total}
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : "true"}
    >
      <rect class="track" y={at.you} width="100%" height={at.height} />
      <rect class="track" y={at.agent} width="100%" height={at.height} />
      {ticks({ from, to, tz }).map((tick) => (
        <>
          {tick.x > 0 && (
            <line class="tick faint" x1={pct(tick.x)} x2={pct(tick.x)} y1="0" y2={at.total} />
          )}
          {axis && (
            <text class={tick.classes} x={pct(tick.x)} y={at.axis - 4} text-anchor={tick.x === 0 ? "start" : "middle"}>
              {tick.label}
            </text>
          )}
        </>
      ))}
      <g class={animate ? "blocks fill-once" : "blocks"}>
        {yours.map(({ run, name }) => block(run, "you", `you, ${name}`))}
        {agents.map((run) => block(run, "agent", "agents running"))}
      </g>
      {now !== undefined && now > from && now < to && (
        <line class="now" x1={pct(((now - from) / span) * 100)} x2={pct(((now - from) / span) * 100)} y1="0" y2={at.total} />
      )}
    </svg>
  );
}

/** Whole local hours that hold everything recorded in the day, and at least eight of them. */
export function dayWindow(hours: MergedHour[], day: string, dayRange: Range, now?: number): Range {
  const { from, to, tz } = dayRange;
  const found = [...runs(hours, from, to, "you"), ...runs(hours, from, to, "agent")];
  const present = now !== undefined && now >= from && now < to ? [now] : [];
  let first = Math.min(...found.map((run) => run.start), ...present);
  let last = Math.max(...found.map((run) => run.end), ...present);
  if (!Number.isFinite(first)) {
    first = hourOfDay(day, 9, tz);
    last = hourOfDay(day, 17, tz);
  }
  let start = Math.floor(localHour(first, tz));
  // The end of the day reads as hour 0 of the next one.
  let end = last >= to ? 24 : Math.ceil(localHour(last, tz));
  end = Math.min(24, Math.max(end, start + 8));
  start = Math.min(start, end - 8);
  return { from: hourOfDay(day, start, tz), to: hourOfDay(day, end, tz), tz };
}

export interface DayProps extends Range {
  day: string;
  hours: MergedHour[];
  /** Names by project id. */
  names: Map<string, string>;
  now?: number;
  animate?: boolean;
}

const Totals = ({ you, agent, ownLabel = "your time" }: { you: number; agent: number; ownLabel?: string }) => (
  <>
    <span class="row-you">
      <span class="sr">{ownLabel} </span>
      <Swatch lane="you" />
      {duration(you)}
    </span>
    <span class="row-agent">
      <span class="sr">agent time </span>
      <Swatch lane="agent" />
      {duration(agent)}
    </span>
  </>
);

export const RowTotals = Totals;

/** One day on one axis: both lanes, then each project under them. */
export function DayTimeline({ day, hours, from, to, tz, names, now, animate }: DayProps) {
  const range = dayWindow(hours, day, { from, to, tz }, now);
  const sum = totals(hours, from, to);
  const projects = projectTotals(hours, from, to);
  const shown = new Map(projects.map((project) => [project.project, names.get(project.project) ?? "No project"]));
  const summary =
    sum.you + sum.agent === 0
      ? "Nothing recorded."
      : `Your time ${duration(sum.you)}, agent time ${duration(sum.agent)}, between ${clock(range.from, tz)} and ${clock(range.to, tz)}. The same data is listed as text below.`;
  return (
    <div class="timeline">
      <div class="row main">
        <div class="lane-names" aria-hidden="true">
          <span><Charge lane="you" /> You</span>
          <span><Charge lane="agent" /> Agents</span>
        </div>
        <div class="row-bar" data-timeline>
          <Lanes hours={hours} {...range} size="large" axis names={shown} now={now} animate={animate} label={summary} />
        </div>
        <span class="row-you head" aria-hidden="true">
          Your time
        </span>
        <span class="row-agent head" aria-hidden="true">
          Agent time
        </span>
      </div>
      {projects.length > 0 && (
        <ul class="rows">
          {projects.map((project) => (
            <li class="row">
              <span class={names.has(project.project) ? "row-name" : "row-name quiet"} title={shown.get(project.project)}>
                {shown.get(project.project)}
              </span>
              <div class="row-bar">
                <Lanes hours={hours} {...range} size="small" project={project.project} animate={animate} />
              </div>
              <Totals you={project.you} agent={project.agent} />
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/**
 * Every slice of the day: one row per hour, 360 slices across. Where both lanes
 * have a slice yours is drawn on top, because a slice gets one state.
 */
export function SliceSheet({ day, hours, from, to, tz }: DayProps) {
  const range = dayWindow(hours, day, { from, to, tz });
  const rows = Array.from({ length: Math.round((range.to - range.from) / SLICES_PER_HOUR) }, (_, i) => range.from + i * SLICES_PER_HOUR);
  return (
    <ul class="sheet" aria-hidden="true">
      {rows.map((start) => (
        <li>
          <span class="mono">{clock(start, tz)}</span>
          <svg width="100%" height="16">
            <rect class="track" width="100%" height="16" />
            {(["agent", "you"] as const).map((lane) =>
              runs(hours, start, start + SLICES_PER_HOUR, lane).map((run) => (
                <rect
                  class={`run ${lane}`}
                  x={pct(((run.start - start) / SLICES_PER_HOUR) * 100)}
                  width={pct(((run.end - run.start) / SLICES_PER_HOUR) * 100)}
                  height="16"
                  fill={lane === "agent" ? "url(#dither)" : undefined}
                />
              )),
            )}
          </svg>
        </li>
      ))}
    </ul>
  );
}

/** The same day as a table, for screen readers and anyone who prefers text. */
export function DayAsText({ hours, from, to, tz, names }: DayProps) {
  const rows = [
    ...projectTotals(hours, from, to).flatMap(({ project }) =>
      runs(hours, from, to, "you", 30, project).map((run) => ({ run, who: "You", project: names.get(project) ?? "No project" })),
    ),
    ...runs(hours, from, to, "agent", 30).map((run) => ({ run, who: "Agents", project: "" })),
  ].sort((a, b) => a.run.start - b.run.start || (a.who < b.who ? 1 : -1));
  if (rows.length === 0) return null;
  return (
    <details class="as-text" id="as-text">
      <summary>Show as text</summary>
      <p class="quiet small">Breaks under five minutes are joined. The length counts only recorded time.</p>
      <div class="scroll" tabindex={0} role="region" aria-label="Day as text">
        <table>
          <thead>
            <tr>
              <th scope="col">From</th>
              <th scope="col">To</th>
              <th scope="col">Who</th>
              <th scope="col">Project</th>
              <th scope="col" class="num">Length</th>
            </tr>
          </thead>
          <tbody>
            {rows.map(({ run, who, project }) => (
              <tr>
                <td class="mono">{clock(run.start, tz)}</td>
                <td class="mono">{clock(run.end, tz)}</td>
                <td>{who}</td>
                <td class="project-cell">{project}</td>
                <td class="num">{duration(run.slices)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </details>
  );
}

export const Charge = ({ lane }: { lane: Lane }) => (
  <svg class="charge-sign" width="14" height="14" viewBox="0 0 27.4 27.4" aria-hidden="true">
    {lane === "you"
      ? <path class="run you" d="M0 9.2h27.4v9H0zM9.2 0h9v27.4h-9z" />
      : <path class="dither-ink" d="M0 9.2h27.4v9H0z" />}
  </svg>
);

export const TotalHeadings = ({ own = "Your time" }: { own?: string }) => (
  <div class="row total-headings" aria-hidden="true">
    <span class="row-you head">{own}</span>
    <span class="row-agent head">Agent time</span>
  </div>
);

/** Private dashboard only. Count each slice once across both lanes. */
export function Balance({ sum }: { sum: ReturnType<typeof totals> }) {
  const total = sum.you + sum.alone;
  if (!total) return null;
  const both = sum.agent - sum.alone;
  const parts = [
    { label: "Only you", value: sum.you - both, start: 0, fill: "var(--plus)" },
    { label: "You and agents", value: both, start: sum.you - both, fill: "url(#overprint)" },
    { label: "Agents without you", value: sum.alone, start: sum.you, fill: "url(#dither)" },
  ].filter(part => part.value > 0);
  return (
    <div class="balance">
      <svg width="100%" height="56" aria-hidden="true">
        {parts.map(part => (
          <rect x={pct(100 * part.start / total)} width={pct(100 * part.value / total)} height="56" fill={part.fill} />
        ))}
      </svg>
      <dl>
        {parts.map(part => (
          <div>
            <dt>
              <svg width="16" height="16" aria-hidden="true"><rect width="16" height="16" fill={part.fill} /></svg>
              {part.label}
            </dt>
            <dd>{duration(part.value)}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}
