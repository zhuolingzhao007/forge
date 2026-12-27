/** Each desktop route carries one JSON object or no arguments. */
export type Route<Request, Result> = { args: [body: Request]; result: Result };
export type Query<Result, Request = never> = {
  args: [Request] extends [never] ? [] : [body?: Request];
  result: Result;
};

export type Success = { ok: boolean };
