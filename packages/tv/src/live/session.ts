import { signal } from "@preact/signals";
import { errorMessage, isApiError, SessionStoppedError, unreachable, unreachableReason } from "../api/client";
import type { Control, LiveBusyConnection, LiveChannel, LiveWatching, ServerEvent, SessionPlan } from "../api/types";
import { t } from "../i18n";
import { Cancel, NetworkError } from "../net/transport";
import { HLS_MIME, type EngineStatus, type PlayerEngine } from "../player/engine";
import type { EngineError } from "../player/recovery";
import { liveControls, remoteAction, type PlayerCommand } from "../player/remote";

/** What a live player needs of the server (the Api; tests give their own). */
export interface LiveServer {
  watchChannel(channelId: number, clientId: string, cancel?: Cancel, takeOver?: number, controls?: Control[]): Promise<LiveWatching>;
  leaveChannel(session: string): Promise<unknown>;
  /** Why a session ended (its connection taken over, say), or null while it goes on. */
  whyLiveEnded(session: string, cancel?: Cancel): Promise<string | null>;
  /** What the channel a session watches is and what the server makes of it, or null while that isn't known. */
  livePlan(session: string, cancel?: Cancel): Promise<SessionPlan | null>;
  /** A playlist or segment, as the TV's player asks for it. */
  media(method: "GET" | "HEAD", url: string, cancel?: Cancel, timeoutMs?: number): Promise<string>;
  url(path: string): string;
}

export interface LiveEnv {
  server: LiveServer;
  engine: () => PlayerEngine;
  /** This TV's own id: watching on it ends what it watched before, so changing channels holds one connection. */
  clientId: string;
  /** The server's events: a channel taken over (`live_taken_over`) is heard before its playlist goes. */
  events: (listener: (e: ServerEvent) => void) => () => void;
  /**
   * Channel up (1) or down (-1), in the order the player goes through
   * them: the user's remote, on another device, does the same with its
   * next and previous. Without it, the remote can only stop the channel.
   */
  step?: (by: 1 | -1) => void;
}

/**
 * Why a channel isn't playing, in words for the person; `canRetry` offers
 * Try again (Watch again when `stopped`: watching ended on the server, its
 * connection taken over or stopped there).
 */
export interface Trouble {
  kind: "busy" | "unavailable" | "stopped" | "missing" | "older" | "away" | "other";
  title: string;
  message: string;
  canRetry: boolean;
  /** All connections in use: what holds each, and whether it may be taken over. */
  connections?: LiveBusyConnection[];
}

/** The connections a `409` from watching says are in use; one a recording holds is never taken over. */
export function busyConnections(e: unknown): LiveBusyConnection[] {
  const body = isApiError(e) ? (e.body as { connections?: unknown } | undefined) : undefined;
  if (!Array.isArray(body?.connections)) return [];
  return (body.connections as LiveBusyConnection[]).map((c) => {
    // A server before recordings doesn't say.
    const recording = c.recording === true;
    return { ...c, recording, can_take_over: c.can_take_over && !recording };
  });
}

/** What holds a connection: "Recording", with who watches it too, if anyone; else who watches it. */
export function holders(c: LiveBusyConnection): string {
  if (!c.recording) return watching(c);
  return [t("livetv.trouble.recording"), c.people > 0 ? watching(c) : ""].filter(Boolean).join(" · ");
}

/** Who watches on a connection: "You, on another device", their names, or how many. */
function watching(c: LiveBusyConnection): string {
  if (c.yours) return t("livetv.trouble.you");
  if (c.watchers.length) return c.watchers.join(", ");
  return c.people === 1 ? t("livetv.trouble.someoneElse") : t("livetv.trouble.people", { count: c.people });
}

/**
 * Watching ended on the server: its connection taken over, stopped there, or
 * let go after the TV asked for nothing for a while. The server's own words
 * (`why`), as it says them in every app; watching again may well work.
 */
export function stoppedTrouble(why: string | null | undefined): Trouble {
  return { kind: "stopped", title: t("livetv.trouble.stopped"), message: why?.trim() || t("livetv.trouble.notWatched"), canRetry: true };
}

/** The session stopped from elsewhere (`session_stopped`): who stopped it, and their message on a line of its own when given, as `stoppedText` and Android. */
export function stoppedSentence(message: string | null, byAdmin: boolean): string {
  const who = byAdmin ? t("livetv.trouble.stoppedByAdmin") : t("livetv.trouble.stoppedElsewhere");
  const words = message?.trim();
  return words ? `${who}\n${words}` : who;
}

/** The server's answer as a trouble (the web's, with the TVs' words for a server out of reach). */
export function troubleOf(e: unknown, channel: string): Trouble {
  const message = errorMessage(e);
  if (isApiError(e, 409)) return { kind: "busy", title: t("livetv.trouble.busy"), message, canRetry: true, connections: busyConnections(e) };
  if (isApiError(e, 410)) return stoppedTrouble(e instanceof SessionStoppedError ? e.note : null);
  if (isApiError(e, 404)) return { kind: "missing", title: t("livetv.trouble.gone"), message, canRetry: false };
  if (isApiError(e, 403)) return { kind: "other", title: t("livetv.trouble.notOpen"), message, canRetry: false };
  if (isApiError(e, 503)) return { kind: "unavailable", title: t("livetv.trouble.notPlaying", { channel }), message, canRetry: true };
  if (unreachable(e)) {
    return { kind: "away", title: t("common.server.cantReach"), message: t("common.server.check", { reason: unreachableReason(e) }), canRetry: true };
  }
  return { kind: "other", title: t("livetv.trouble.didntStart", { channel }), message, canRetry: true };
}

// Failures the live controller finds itself, logged as they are and put in words where they are shown.
const STARTED_LATE = "it didn't start in time";
const STREAM_ENDED = "the stream ended";
const STALLED = "it stalled";

/** A failure's detail as the person reads it: this controller's own in words, the TV's player's as it said it. */
function detailWords(detail: string): string {
  if (detail === STARTED_LATE) return t("livetv.trouble.startedLate");
  if (detail === STREAM_ENDED) return t("livetv.trouble.streamEnded");
  return detail === STALLED ? t("livetv.trouble.stalled") : detail;
}

export type LivePhase = "tuning" | "playing" | "buffering" | "error";

export interface LiveState {
  channel: LiveChannel;
  phase: LivePhase;
  trouble: Trouble | null;
  /** The channel's picture (or sound) has started. */
  shown: boolean;
  /** It has sound and no picture (a radio channel). */
  audioOnly: boolean;
  /** Counts each channel tuned by the person (not a recovery), so the banner shows anew. */
  tunes: number;
  /** What the channel is and what the server makes of it, as the server last said: asked once as it shows, for the badge, and by the details while they are open. `null` before, and as another tunes. */
  plan: SessionPlan | null;
  /** Time from tuning to the channel's first frame, in ms (Playback details' First frame, as a film's); `null` before it shows. */
  firstFrameMs: number | null;
  /** Times the channel stopped to wait for more once it played (Playback details' Stalls, as a film's). */
  stalls: number;
}

/** The server waits for the channel's first segments before it answers the playlist. */
const PLAYLIST_WAIT_MS = 45_000;
/** No picture this long after the playlist came: the channel didn't start. */
const START_WAIT_MS = 30_000;
/** Trying again after the engine fails, this many times, a second, then three later. */
const RETRIES = 2;
/** The audio is checked for a picture this long after it starts. */
const PICTURE_CHECK_MS = 1_500;
/**
 * A stall this long and the server is asked whether watching ended there:
 * a TV's player says nothing of a playlist that has gone (`410`), it only
 * stops once what it holds runs out.
 */
const STALL_CHECK_MS = 5_000;
/** A stall this long: watched anew, as a failure. */
const STALL_GIVE_UP_MS = 20_000;
/** The details ask the plan again this long after each answer, for the provider's bitrate as it is now. */
const PLAN_MS = 2_500;

/**
 * Whether the channel the TV plays has a picture, as the server's plan
 * says: the transcoder sends the TV only the streams it found, so a plan
 * without video is a stream without one. `null` before it is known, and
 * from a server whose plan doesn't say what it makes of the video.
 */
function planHasVideo(plan: SessionPlan | null): boolean | null {
  if (!plan) return null;
  if (plan.video_codec) return true;
  return plan.video === "none" ? false : null;
}

/**
 * A live channel playing on the TV's own player (the web's LivePlayerPage
 * without the page): watching it on the server with this TV's id and a
 * keyed playlist address, the engine on that playlist from its live edge,
 * changing channels, the server told at once when watching ends. Live is
 * live: no pause, rewind or skip.
 */
export class LiveController {
  readonly state = signal<LiveState>(null as unknown as LiveState);
  private readonly env: LiveEnv;
  private engineRef: PlayerEngine | null = null;
  private session: string | null = null;
  /** The session watched last, kept once it ends: the server's word of who stopped it may come after its `410`. */
  private watched: string | null = null;
  private generation = 0;
  private cancel: Cancel | null = null;
  private retries = 0;
  private startTimer: ReturnType<typeof setTimeout> | null = null;
  private pictureTimer: ReturnType<typeof setTimeout> | null = null;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  private stallTimer: ReturnType<typeof setTimeout> | null = null;
  /** The details are open: the plan of the session watched is asked again and again. */
  private detailsOpen = false;
  private planTimer: ReturnType<typeof setTimeout> | null = null;
  /** The asking of the plan now under way, or waited for; another session's, or the details closing, ends it. */
  private planCancel: Cancel | null = null;
  private unsubscribe: (() => void) | null = null;
  private closed = false;
  /** The TV hid the app: nothing is watched until it shows again. */
  private hidden = false;
  /** When the channel playing was last tuned, for its First frame. */
  private tunedAt = 0;

  constructor(channel: LiveChannel, env: LiveEnv) {
    this.env = env;
    this.state.value = { channel, phase: "tuning", trouble: null, shown: false, audioOnly: false, tunes: 0, plan: null, firstFrameMs: null, stalls: 0 };
  }

  get engine(): PlayerEngine | null {
    return this.engineRef;
  }

  private patch(p: Partial<LiveState>): void {
    this.state.value = { ...this.state.value, ...p };
  }

  private ensureEngine(): PlayerEngine {
    if (this.engineRef) return this.engineRef;
    const engine = this.env.engine();
    engine.setListener({
      status: (s) => this.onStatus(s),
      firstFrame: () => this.onFirstFrame(),
      error: (e) => this.onEngineError(e),
      tracks: () => undefined,
    });
    this.engineRef = engine;
    return engine;
  }

  /** Watches `channel` from its live edge; what was watched before ends. */
  tune(channel: LiveChannel): void {
    if (this.closed) return;
    if (!this.unsubscribe) this.unsubscribe = this.env.events((e) => this.onEvent(e));
    this.retries = 0;
    this.patch({ tunes: this.state.value.tunes + 1 });
    void this.start(channel);
  }

  /**
   * Someone took over the connection of the channel playing
   * (`live_taken_over`): it stops at once, with the server's words, and
   * isn't watched again by itself. The event names the channel, not the
   * session (a stream's reader never learns its own), and the server ends
   * every viewer of it, each with an event of its own: the first says so,
   * the others change nothing, unless a `410` without words said so first.
   * The session stopped from another device or by the server's
   * administrator (`session_stopped`) stops the same way, saying who and
   * why. The user's remote changes channel.
   */
  private onEvent(e: ServerEvent): void {
    if (this.closed) return;
    if (e.type === "player_command") {
      this.obey(e);
      return;
    }
    const st = this.state.value;
    let trouble: Trouble;
    if (e.type === "live_taken_over" && e.channel_id === st.channel.id) trouble = stoppedTrouble(e.message);
    // Its own session: the one playing, or the one whose end the card already says.
    else if (e.type === "session_stopped" && e.session_id === (st.phase === "error" ? this.watched : this.session)) trouble = stoppedTrouble(stoppedSentence(e.message, e.by_admin));
    else return;
    if (st.phase === "error") {
      // Only a card without the server's words takes these: another stop's words stay.
      const wordless = stoppedTrouble(null).message;
      if (st.trouble?.kind === "stopped" && trouble.message !== wordless && st.trouble.message === wordless) this.patch({ trouble });
      return;
    }
    // Its session is gone on the server: nothing to leave.
    this.session = null;
    this.fail(trouble);
  }

  /**
   * A command of the user's remote for the session watched: next and
   * previous are channel up and down (remote.ts has the rule). The new
   * channel's watch tells the server, and so the remote.
   */
  private obey(command: PlayerCommand): void {
    const step = this.env.step;
    if (this.state.value.phase === "error") return;
    const action = remoteAction({ kind: "live", session: this.session, hasOrder: !!step }, command);
    if (action.act === "channel") step?.(action.by);
  }

  /**
   * A channel step starts (CH+ or CH−, or the remote's next or previous):
   * the answer says whether the channel it finds, a moment later, may
   * still be tuned. Not once another was tuned meanwhile (from the
   * channel list, say), nor once the player stopped watching (hidden or
   * gone; for the remote, stopped on the server too, as it obeys nothing
   * then): the step would undo what came since.
   */
  stepStarts(remote: boolean): () => boolean {
    const tunes = this.state.value.tunes;
    return () => !this.closed && !this.hidden && this.state.value.tunes === tunes && !(remote && this.state.value.phase === "error");
  }

  /** The same channel again (Try again). */
  retry(): void {
    this.tune(this.state.value.channel);
  }

  /** Every connection in use: the same channel, on the connection channel `channelId` holds (Watch here instead). */
  takeOver(channelId: number): void {
    this.retries = 0;
    void this.start(this.state.value.channel, channelId);
  }

  private async start(channel: LiveChannel, takeOver?: number): Promise<void> {
    if (this.closed) return;
    const mine = ++this.generation;
    this.clearTimers();
    this.cancel?.cancel();
    const cancel = new Cancel();
    this.cancel = cancel;
    this.engineRef?.stop();
    this.leave();
    // Another channel's stalls say nothing of this one.
    const stalls = channel.id === this.state.value.channel.id ? this.state.value.stalls : 0;
    this.tunedAt = Date.now();
    this.patch({ channel, phase: "tuning", trouble: null, shown: false, audioOnly: false, plan: null, firstFrameMs: null, stalls });
    const server = this.env.server;
    let watching: LiveWatching;
    try {
      watching = await server.watchChannel(channel.id, this.env.clientId, cancel, takeOver, liveControls(!!this.env.step));
    } catch (e) {
      if (mine === this.generation && !isCancelled(e)) this.fail(troubleOf(e, channel.name));
      return;
    }
    if (mine !== this.generation) {
      void server.leaveChannel(watching.session_id).catch(() => undefined);
      return;
    }
    this.session = this.watched = watching.session_id;
    if (this.detailsOpen) this.askPlan();
    this.patch({ channel: { ...channel, ...watching.channel } });
    // An older server's address needs the token, which the TV's player can't send.
    if (!/\/api\/live\/media\//.test(watching.url)) {
      this.fail({ kind: "older", title: t("livetv.trouble.olderTitle"), message: t("livetv.trouble.olderMessage"), canRetry: false });
      return;
    }
    const playlist = server.url(watching.url);
    try {
      // The channel's first segments, before the player asks: a TV's player gives up sooner than the server takes to tune.
      await server.media("GET", playlist, cancel, PLAYLIST_WAIT_MS);
    } catch (e) {
      if (mine !== this.generation || isCancelled(e)) return;
      if (!isApiError(e, 410)) {
        this.fail(troubleOf(e, channel.name));
        return;
      }
      // Ended before it played (taken over, say): the playlist's answer isn't read for words, the session's own address says why.
      const why = await server.whyLiveEnded(watching.session_id).catch(() => null);
      if (mine !== this.generation) return;
      this.session = null;
      this.fail(stoppedTrouble(why));
      return;
    }
    if (mine !== this.generation) return;
    const engine = this.ensureEngine();
    engine.prepare({ url: playlist, hls: true, live: true, mime: HLS_MIME, startMs: 0, durationHintMs: null, video: null, audioCodec: null }, true);
    this.startTimer = setTimeout(() => {
      if (mine === this.generation && !this.state.value.shown) this.onEngineError({ kind: "other", detail: STARTED_LATE });
    }, START_WAIT_MS);
  }

  private onStatus(s: EngineStatus): void {
    const st = this.state.value;
    if (st.phase === "error" || st.phase === "tuning") return;
    if (s === "buffering") {
      // A stall: it played, and stopped to wait for more.
      this.patch({ phase: "buffering", stalls: st.phase === "playing" ? st.stalls + 1 : st.stalls });
      this.watchStall();
    } else if (s === "ready") {
      this.clearStall();
      this.patch({ phase: "playing" });
    } else if (s === "ended") this.onEngineError({ kind: "other", detail: STREAM_ENDED });
  }

  /** A stall that lasts: the server says whether watching ended (and why); one that goes on is a failure. */
  private watchStall(): void {
    if (this.stallTimer !== null) return;
    const mine = this.generation;
    const stalled = () => mine === this.generation && this.state.value.phase === "buffering";
    this.stallTimer = setTimeout(() => {
      this.stallTimer = setTimeout(() => {
        this.stallTimer = null;
        if (stalled()) this.onEngineError({ kind: "other", detail: STALLED });
      }, STALL_GIVE_UP_MS - STALL_CHECK_MS);
      const session = this.session;
      if (!stalled() || !session) return;
      void this.env.server
        .whyLiveEnded(session)
        .catch(() => null)
        .then((why) => {
          if (why === null || !stalled()) return;
          this.session = null;
          this.fail(stoppedTrouble(why));
        });
    }, STALL_CHECK_MS);
  }

  private clearStall(): void {
    if (this.stallTimer !== null) clearTimeout(this.stallTimer);
    this.stallTimer = null;
  }

  private onFirstFrame(): void {
    if (this.startTimer !== null) clearTimeout(this.startTimer);
    this.startTimer = null;
    const firstFrameMs = this.state.value.firstFrameMs ?? Date.now() - this.tunedAt;
    this.patch({ shown: true, phase: "playing", firstFrameMs });
    // How it plays, for the badge: asked once, unless the details already ask.
    if (!this.planCancel) this.askPlan();
    const mine = this.generation;
    if (this.pictureTimer !== null) clearTimeout(this.pictureTimer);
    this.pictureTimer = setTimeout(() => {
      this.pictureTimer = null;
      if (mine !== this.generation) return;
      this.patch({ audioOnly: this.soundOnly() });
    }, PICTURE_CHECK_MS);
  }

  /**
   * Sound and no picture, as the server's plan says, else as the player
   * lists its streams. Not known is a picture, which the radio card would
   * hide.
   */
  private soundOnly(): boolean {
    return (planHasVideo(this.state.value.plan) ?? this.engineRef?.hasVideo?.() ?? null) === false;
  }

  /**
   * The TV's player failed: the server is asked first whether watching
   * ended there (someone took the connection over, or it was stopped),
   * which the player can't say, then it is watched anew, twice, the first
   * time after a second: a take-over's event, on its way as the stream
   * breaks off, stops it before it asks for a connection that is gone.
   */
  private onEngineError(e: EngineError): void {
    // Stopped already (watching ended on the server, or it failed): the player's last words change nothing.
    if (this.closed || this.state.value.phase === "error") return;
    const channel = this.state.value.channel;
    console.warn(`pley: live ${channel.name}: the player failed (${e.kind}${"detail" in e ? `: ${e.detail}` : ""})`);
    const mine = ++this.generation;
    this.clearTimers();
    this.engineRef?.stop();
    this.patch({ phase: "tuning" });
    const session = this.session;
    const ended = session ? this.env.server.whyLiveEnded(session).catch(() => null) : Promise.resolve(null);
    void ended.then((why) => {
      if (mine !== this.generation || this.closed) return;
      const stopped = e.kind === "stopped" || (e.kind === "http" && e.status === 410);
      if (why !== null || stopped) {
        // Its session is gone on the server: nothing to leave.
        if (why !== null) this.session = null;
        this.fail(stoppedTrouble(why || (e.kind === "stopped" ? e.message : null)));
        return;
      }
      this.afterFailure(e, channel);
    });
  }

  private afterFailure(e: EngineError, channel: LiveChannel): void {
    if (this.retries < RETRIES) {
      // Watched anew: the server may have let the channel go, or the network blinked.
      this.retries++;
      const mine = ++this.generation;
      this.clearTimers();
      this.engineRef?.stop();
      this.patch({ phase: "tuning" });
      this.retryTimer = setTimeout(() => {
        this.retryTimer = null;
        if (mine === this.generation) void this.start(channel);
      }, this.retries === 1 ? 1_000 : 3_000);
      return;
    }
    const detail = "detail" in e ? e.detail : "";
    this.fail({
      kind: "other",
      title: t("livetv.trouble.channelStopped", { channel: channel.name }),
      message: detail ? t("livetv.trouble.playerSaid", { detail: detailWords(detail) }) : "",
      canRetry: true,
    });
  }

  private fail(trouble: Trouble): void {
    this.generation++;
    this.clearTimers();
    this.engineRef?.stop();
    this.leave();
    this.patch({ phase: "error", trouble });
  }

  /**
   * The TV hid the app: watching ends on the server, to start again when it
   * shows, unless it had stopped there (taken over, say).
   */
  suspend(): void {
    this.hidden = true;
    this.generation++;
    this.cancel?.cancel();
    this.clearTimers();
    this.engineRef?.stop();
    this.leave();
  }

  /**
   * The TV shows the app again: the channel from its live edge. One that
   * stopped on the server keeps its card, and is watched again only with
   * Watch again (as Android's).
   */
  resume(): void {
    if (this.closed) return;
    this.hidden = false;
    const st = this.state.value;
    if (st.phase === "error" && st.trouble?.kind === "stopped") return;
    this.retries = 0;
    void this.start(st.channel);
  }

  /** The player goes: watching ends on the server at once. */
  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.generation++;
    this.unsubscribe?.();
    this.unsubscribe = null;
    this.cancel?.cancel();
    this.clearTimers();
    this.leave();
    this.engineRef?.release();
    this.engineRef = null;
  }

  /**
   * The player's details open or close. While they are open the server is
   * asked what the channel is and what it makes of it (`state.plan`), and
   * again 2.5 s after each answer, for the provider's bitrate as it is now;
   * a channel change asks of the new session. Closed, what the server said
   * stays, for the badge, and nothing more is asked.
   */
  setDetailsOpen(open: boolean): void {
    this.detailsOpen = open;
    // An asking under way is left to answer: for the details as they open, for the badge once they close.
    if (this.planCancel && this.planTimer === null) return;
    this.stopPlan();
    if (open) this.askPlan();
  }

  /**
   * Asks the plan of the session watched, and again after each answer while
   * the details are open. Without them it is asked once, as the channel
   * shows, for the badge: a channel the server doesn't know by then has no
   * badge until the details ask. Asking starts no transcode.
   */
  private askPlan(): void {
    const session = this.session;
    if (!session || this.closed) return;
    this.stopPlan();
    const cancel = new Cancel();
    this.planCancel = cancel;
    const again = () => {
      if (this.planCancel !== cancel) return;
      if (!this.detailsOpen) {
        this.planCancel = null;
        return;
      }
      this.planTimer = setTimeout(() => {
        this.planTimer = null;
        this.askPlan();
      }, PLAN_MS);
    };
    this.env.server.livePlan(session, cancel).then(
      (plan) => {
        if (this.planCancel !== cancel) return;
        // Not known yet (the server is still looking at the channel): what was known stays.
        if (plan) {
          // What it says of a picture is the TV's: a radio card goes up or down with it.
          const video = planHasVideo(plan);
          this.patch(video === null ? { plan } : { plan, audioOnly: !video });
        }
        again();
      },
      // The server didn't answer: asked again like any other time, and a session that ended is found by the player's own failure.
      () => again(),
    );
  }

  private stopPlan(): void {
    this.planCancel?.cancel();
    this.planCancel = null;
    if (this.planTimer !== null) clearTimeout(this.planTimer);
    this.planTimer = null;
  }

  private leave(): void {
    const session = this.session;
    this.session = null;
    this.stopPlan();
    if (session) void this.env.server.leaveChannel(session).catch(() => undefined);
  }

  private clearTimers(): void {
    if (this.startTimer !== null) clearTimeout(this.startTimer);
    if (this.pictureTimer !== null) clearTimeout(this.pictureTimer);
    if (this.retryTimer !== null) clearTimeout(this.retryTimer);
    this.startTimer = this.pictureTimer = this.retryTimer = null;
    this.clearStall();
  }
}

function isCancelled(e: unknown): boolean {
  return e instanceof NetworkError && e.cancelled;
}

