--!strict
export type Request = { width: number, yStart: number, yEnd: number, aovs: boolean }
export type Reply = {
    color: string,
    albedo: string,
    normal: string,
    stats: { directClamped: number, directTests: number },
}
export type RenderTile = (Request) -> Reply

return {}
