import type { Config } from "../config.ts";
import { duration, monthOf, shortDay, weekRange } from "../days.ts";
import { page, type Viewer } from "../layout.tsx";
import { SLICES_PER_HOUR } from "../masks.ts";
import type { DayTotals, ProfileStats } from "../store.ts";
import { RowTotals, Charge, TotalHeadings } from "../timeline.tsx";
import { Bars } from "./dashboard.tsx";

/** One pair of bars per day: own time above the line, agent time below it, on one scale. */
function DayBars({ days }: { days: DayTotals[] }) {
  const slots = 84;
  const peakYou = Math.max(...days.map((day) => day.you), SLICES_PER_HOUR * 2);
  const peakAgent = Math.max(...days.map((day) => day.agent), SLICES_PER_HOUR);
  const height = 240;
  const scale = height / (peakYou + peakAgent);
  const zero = Math.round(peakYou * scale) + 8;
  const step = peakYou > SLICES_PER_HOUR * 6 ? 4 : 2;
  const guides = Array.from({ length: Math.floor(peakYou / SLICES_PER_HOUR / step) }, (_, i) => (i + 1) * step);
  const bar = 100 / slots;
  const tip = (day: DayTotals) => `${shortDay(day.day)}: own time ${duration(day.you)}, agent time ${duration(day.agent)}`;
  return (
    <div class="day-bars" data-timeline>
      <svg
        class="lanes"
        width="100%"
        height={height + 40}
        role="img"
        aria-label="Own time and agent time for each day in the last 12 weeks. The same data is listed as text below."
      >
        {guides.map((hours) => (
          <>
            <line class="tick" x1="0" x2="100%" y1={zero - hours * SLICES_PER_HOUR * scale} y2={zero - hours * SLICES_PER_HOUR * scale} />
            <text class="clock" x="100%" dx="8" y={zero - hours * SLICES_PER_HOUR * scale + 4}>
              {hours}h
            </text>
          </>
        ))}
        <line class="zero" x1="0" x2="100%" y1={zero} y2={zero} />
        {days.map((day, i) => (
          <>
            {day.day.endsWith("-01") || (i === 0 && Number(day.day.slice(8)) < 22) ? (
              <text class="clock" x={`${i * bar}%`} y={height + 36}>
                {monthOf(day.day)}
              </text>
            ) : null}
            {day.you > 0 && (
              <rect
                class="run you"
                x={`${(i + 0.15) * bar}%`}
                width={`${bar * 0.7}%`}
                y={zero - 1 - Math.max(day.you * scale, 1)}
                height={Math.max(day.you * scale, 1)}
              />
            )}
            {day.agent > 0 && (
              <rect
                class="run agent"
                x={`${(i + 0.15) * bar}%`}
                width={`${bar * 0.7}%`}
                y={zero + 1}
                height={Math.max(day.agent * scale, 1)}
                fill="url(#dither)"
              />
            )}
            <rect class="hit" x={`${i * bar}%`} width={`${bar}%`} y="0" height={height + 16} data-tip={tip(day)} />
          </>
        ))}
      </svg>
    </div>
  );
}

export interface ProfileProps {
  handle: string;
  stats: ProfileStats;
  /** Published projects by id. */
  names: Map<string, string>;
  /** Shown inside another page, so headings start lower. */
  preview?: boolean;
}

/** Everything a public page shows. The sign-up preview renders this same component. */
export function ProfileBody({ handle, stats, names, preview }: ProfileProps) {
  const Title = preview ? "p" : "h1";
  const week = stats.weeks[0]!;
  const most = Math.max(1, ...stats.weeks.flatMap((item) => [item.you, item.agent]));
  const projects = stats.projects.filter((project) => names.has(project.project));
  const mostProject = Math.max(1, ...projects.flatMap((item) => [item.you, item.agent]));
  return (
    <>
      <div class="page-head">
        <Title class="handle">
          @<span data-handle-preview={preview ? "" : undefined}>{handle}</span>
        </Title>
      </div>
      <dl class="figures">
        <div>
          <dt>
            <Charge lane="you" />
            Own time
          </dt>
          <dd>{duration(week.you)}<span class="aside">This week</span></dd>
        </div>
        <div>
          <dt>
            <Charge lane="agent" />
            Agent time
          </dt>
          <dd>{duration(week.agent)}<span class="aside">This week</span></dd>
        </div>
      </dl>
      <div class="card">
        {preview ? <h3>Daily totals, last 12 weeks</h3> : <h2>Daily totals, last 12 weeks</h2>}
        <DayBars days={stats.days} />
        {!preview && (
          <details class="as-text">
            <summary>Show as text</summary>
            <div class="scroll" tabindex={0} role="region" aria-label="Daily totals as text">
              <table>
                <thead>
                  <tr>
                    <th scope="col">Day</th>
                    <th scope="col" class="num">
                      Own time
                    </th>
                    <th scope="col" class="num">
                      Agent time
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {stats.days.toReversed().map((day) => (
                    <tr>
                      <td>{shortDay(day.day)}</td>
                      <td class="num">{duration(day.you)}</td>
                      <td class="num">{duration(day.agent)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </details>
        )}
      </div>
      <div class="card">
        {preview ? <h3>Weekly totals</h3> : <h2>Weekly totals</h2>}
        <TotalHeadings own="Own time" />
        <ul class="rows">
          {(preview ? stats.weeks.slice(0, 3) : stats.weeks).map((item) => (
            <li class="row">
              <span class="row-name">{item.partial ? "This week" : weekRange(item.day)}</span>
              <div class="row-bar">
                <Bars you={item.you / most} agent={item.agent / most} />
              </div>
              <RowTotals you={item.you} agent={item.agent} ownLabel="own time" />
            </li>
          ))}
        </ul>
      </div>
      {projects.length > 0 && (
        <div class="card">
          <h2>Projects, last 12 weeks</h2>
          <TotalHeadings own="Own time" />
          <ul class="rows">
            {projects.map((project) => (
              <li class="row">
                <span class="row-name" title={names.get(project.project)}>
                  {names.get(project.project)}
                </span>
                <div class="row-bar">
                  <Bars you={project.you / mostProject} agent={project.agent / mostProject} />
                </div>
                <RowTotals you={project.you} agent={project.agent} ownLabel="own time" />
              </li>
            ))}
          </ul>
        </div>
      )}
    </>
  );
}

export const profile = (config: Config, viewer: Viewer | null, props: ProfileProps) =>
  page({
    title: `@${props.handle} on Ionic`,
    description: `Daily and weekly time totals for @${props.handle}.`,
    config,
    viewer,
    children: (
      <>
        <ProfileBody {...props} />
        <p class="quiet small sync">
          Agent time is how long at least one agent was running. It is never added to own time. Totals are reported by Ionic on this person's
          own computers.
        </p>
      </>
    ),
  });
