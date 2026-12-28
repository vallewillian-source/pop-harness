export type LiveSeat = { grant: (live: boolean) => void };

const waiting: LiveSeat[] = [];
let holder: LiveSeat | null = null;

function settle(): void {
    const next = waiting[waiting.length - 1] ?? null;
    if (next === holder) return;
    const previous = holder;
    holder = next;
    previous?.grant(false);
    next?.grant(true);
}

export function claimLive(seat: LiveSeat): void {
    if (!waiting.includes(seat)) waiting.push(seat);
    settle();
}

export function releaseLive(seat: LiveSeat): void {
    const index = waiting.indexOf(seat);
    if (index !== -1) waiting.splice(index, 1);
    settle();
}
