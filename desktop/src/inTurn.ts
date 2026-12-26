/**
 * Calls that wait for their turn: the icons and the sizes of a long list are asked one by one, and each kind
 * has only so many calls open at a time. Without this a list of 300 applications would start 600 reads at once.
 */

/** Who is running and who waits, for one kind of call. */
export interface Turns {
  running: number
  waiting: (() => void)[]
}

/** Runs `work` when fewer than `atOnce` of its kind are running, in the order they came. */
export function inTurn<T>(turns: Turns, atOnce: number, work: () => Promise<T>): Promise<T> {
  return new Promise<T>((resolve) => {
    const start = () => {
      turns.running += 1
      resolve(
        work().finally(() => {
          turns.running -= 1
          turns.waiting.shift()?.()
        }),
      )
    }
    if (turns.running < atOnce) start()
    else turns.waiting.push(start)
  })
}
