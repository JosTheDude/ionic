import type { Config } from "../config.ts";
import { addDays, dayStart, duration, hourOfDay, localHour, longDay, nowSlice, today, weekdayDay, weekRange, weekStart } from "../days.ts";
import { page, type Viewer } from "../layout.tsx";
import { type MergedHour, projectTotals, runs, totals } from "../merge.ts";
import { DayAsText, DayTimeline, Lanes, RowTotals, Swatch } from "../timeline.tsx";
import { Command, Install } from "./landing.tsx";

export interface DashboardProps {
  config: Config;
  viewer: Viewer;
  view: "day" | "week";
  day: string;
  tz: string;
  hours: MergedHour[];
  names: Map<string, string>;
  lastSync: Date | null;
  /** False until a computer has signed in or sent something. */
  hasDevices: boolean;
}

/** The slices a view needs. */
export function viewRange(view: "day" | "week", day: string, tz: string) {
  const first = view === "week" ? weekStart(day) : day;
  return { from: dayStart(first, tz), to: dayStart(addDays(first, view === "week" ? 7 : 1), tz) };
}

const Figures = ({ sum }: { sum: { you: number; agent: number; alone: number } }) => (
  <dl class="figures">
    <div>
      <dt>
        <Swatch lane="you" />
        Your time
      </dt>
      <dd>{duration(sum.you)}</dd>
    </div>
    <div>
      <dt>
        <Swatch lane="agent" />
        Agent time
      </dt>
      <dd>
        {duration(sum.agent)}
        {sum.alone > 0 && <span class="aside">{duration(sum.alone)} without you</span>}
      </dd>
    </div>
  </dl>
);

const LastSync = ({ at }: { at: Date | null }) =>
  at ? (
    <p class="sync quiet small">
      Last synced{" "}
      <time datetime={at.toISOString()} data-ago>
        {at.toISOString().slice(0, 16).replace("T", " ")} UTC
      </time>
    </p>
  ) : (
    <p class="sync quiet small">Not synced yet</p>
  );

function Day({ day, tz, hours, names, lastSync }: DashboardProps) {
  const { from, to } = viewRange("day", day, tz);
  const now = nowSlice();
  const props = { day, hours, from, to, tz, names, now };
  const sum = totals(hours, from, to);
  return (
    <>
      <Figures sum={sum} />
      <div class="card">
        <DayTimeline {...props} />
        {sum.you + sum.agent === 0 && (
          <p class="nothing">{now >= from && now < to ? "Nothing recorded yet today." : "Nothing was recorded on this day."}</p>
        )}
        <DayAsText {...props} />
      </div>
      <LastSync at={lastSync} />
    </>
  );
}

function Week({ day, tz, hours, names, lastSync }: DashboardProps) {
  const monday = weekStart(day);
  const { from, to } = viewRange("week", day, tz);
  const now = nowSlice();
  const days = Array.from({ length: 7 }, (_, i) => {
    const date = addDays(monday, i);
    const range = viewRange("day", date, tz);
    return { date, ...range, sum: totals(hours, range.from, range.to) };
  });

  // Every day shares one set of clock hours, so the rows can be compared.
  let first = 24;
  let last = 0;
  for (const item of days) {
    for (const run of [...runs(hours, item.from, item.to, "you", 30), ...runs(hours, item.from, item.to, "agent", 30)]) {
      first = Math.min(first, Math.floor(localHour(run.start, tz)));
      last = Math.max(last, run.end >= item.to ? 24 : Math.ceil(localHour(run.end, tz)));
    }
  }
  if (first >= last) [first, last] = [9, 17];
  last = Math.min(24, Math.max(last, first + 8));
  first = Math.min(first, last - 8);

  const projects = projectTotals(hours, from, to);
  const most = Math.max(1, ...projects.flatMap((project) => [project.you, project.agent]));
  return (
    <>
      <Figures sum={totals(hours, from, to)} />
      <div class="card">
        <div class="timeline">
          <div class="row axis-row">
            <span></span>
            <div class="row-bar">
              <HourLabels first={first} last={last} />
            </div>
            <span class="row-you head" aria-hidden="true">
              Your time
            </span>
            <span class="row-agent head" aria-hidden="true">
              Agent time
            </span>
          </div>
          <ul class="rows">
            {days.map(({ date, sum, from: start }) => (
              <li class="row">
                {start > now ? (
                  <span class="row-name quiet">{weekdayDay(date)}</span>
                ) : (
                  <a class="row-name" href={`/app?day=${date}`}>
                    {weekdayDay(date)}
                  </a>
                )}
                <div class="row-bar">
                  <Lanes hours={hours} from={hourOfDay(date, first, tz)} to={hourOfDay(date, last, tz)} tz={tz} size="small" now={now} />
                </div>
                {start <= now && <RowTotals you={sum.you} agent={sum.agent} />}
              </li>
            ))}
          </ul>
        </div>
      </div>
      {projects.length > 0 && (
        <div class="card">
          <h2>Projects this week</h2>
          <ul class="rows">
            {projects.map((project) => (
              <li class="row">
                <span class={names.has(project.project) ? "row-name" : "row-name quiet"} title={names.get(project.project)}>
                  {names.get(project.project) ?? "No project"}
                </span>
                <div class="row-bar">
                  <Bars you={project.you / most} agent={project.agent / most} />
                </div>
                <RowTotals you={project.you} agent={project.agent} />
              </li>
            ))}
          </ul>
        </div>
      )}
      <LastSync at={lastSync} />
    </>
  );
}

const HourLabels = ({ first, last }: { first: number; last: number }) => {
  const span = last - first;
  const wide = span <= 14 ? 1 : 2;
  const narrow = span <= 8 ? 2 : span <= 14 ? 4 : 6;
  return (
    <svg class="lanes" width="100%" height="20" aria-hidden="true">
      {Array.from({ length: span }, (_, i) => first + i)
        .filter((hour) => hour % wide === 0)
        .map((hour) => (
          <text
            class={hour % narrow === 0 ? "clock" : "clock wide"}
            x={`${((hour - first) / span) * 100}%`}
            y="14"
            text-anchor={hour === first ? "start" : "middle"}
          >
            {String(hour).padStart(2, "0")}:00
          </text>
        ))}
    </svg>
  );
};

/** Two lengths to compare, as fractions of the longest one shown. */
export const Bars = ({ you, agent }: { you: number; agent: number }) => (
  <svg class="lanes small" width="100%" height="20" aria-hidden="true">
    {you > 0 && <rect class="run you" y="0" width={`${Math.max(you * 100, 0.4)}%`} height="8" />}
    {agent > 0 && <rect class="run agent" y="12" width={`${Math.max(agent * 100, 0.4)}%`} height="8" fill="url(#dither)" />}
  </svg>
);

const FirstRun = ({ config }: { config: Config }) => (
  <div class="card first-run">
    <h2>Connect your first computer</h2>
    <ol class="steps">
      <li>
        <h3>Install Ionic</h3>
        <Install appUrl={config.appUrl} />
      </li>
      <li>
        <h3>Start recording</h3>
        <Command text="ionic start" />
      </li>
      <li>
        <h3>Sign it in</h3>
        <Command text={`ionic login --server ${config.appUrl}`} />
        <p class="quiet">Open the link shown in your terminal. Approve it only if the code matches.</p>
      </li>
      <li>
        <h3>Keep working</h3>
        <p class="quiet">This page updates by itself after the first sync.</p>
      </li>
    </ol>
  </div>
);

/** The part of the page that is fetched again after each sync. */
export const LiveRegion = (props: DashboardProps) =>
  !props.hasDevices ? <FirstRun config={props.config} /> : props.view === "week" ? <Week {...props} /> : <Day {...props} />;

const Arrow = ({ back }: { back?: boolean }) => (
  <svg class="icon" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
    <path d={back ? "M10 3.5 5.5 8l4.5 4.5" : "M6 3.5 10.5 8 6 12.5"} stroke-linecap="round" stroke-linejoin="round" />
  </svg>
);

export function dashboard(props: DashboardProps) {
  const { config, viewer, view, day, tz } = props;
  const present = today(tz);
  const step = view === "week" ? 7 : 1;
  const latest = view === "week" ? weekStart(day) >= weekStart(present) : day >= present;
  const link = (to: string, as = view) => {
    const query = new URLSearchParams();
    if (to !== present) query.set("day", to);
    if (as === "week") query.set("view", "week");
    return query.size ? `/app?${query}` : "/app";
  };
  const next = addDays(day, step);
  const title = view === "week" ? weekRange(weekStart(day)) : longDay(day);
  const live = new URLSearchParams({ part: "live", view, ...(latest ? {} : { day }) });
  return page({
    title: `${title}, Ionic`,
    config,
    viewer,
    current: "app",
    children: (
      <>
        <div class="page-head">
          <div>
            <h1>{title}</h1>
          </div>
          {props.hasDevices && (
            <nav class="controls" aria-label="Choose a day">
              <div class="segments">
                <a href={link(day, "day")} aria-current={view === "day" ? "true" : undefined}>
                  Day
                </a>
                <a href={link(day, "week")} aria-current={view === "week" ? "true" : undefined}>
                  Week
                </a>
              </div>
              <div class="steps-nav">
                <a class="button icon-only" href={link(addDays(day, -step))} aria-label={`Previous ${view}`}>
                  <Arrow back />
                </a>
                {latest ? (
                  <span class="button icon-only disabled" aria-hidden="true">
                    <Arrow />
                  </span>
                ) : (
                  <a class="button icon-only" href={link(next > present ? present : next)} aria-label={`Next ${view}`}>
                    <Arrow />
                  </a>
                )}
                {!latest && (
                  <a class="button" href={link(present)}>
                    {view === "week" ? "This week" : "Today"}
                  </a>
                )}
              </div>
            </nav>
          )}
        </div>
        <div id="live" data-live={`/app?${live}`}>
          <LiveRegion {...props} />
        </div>
      </>
    ),
  });
}
