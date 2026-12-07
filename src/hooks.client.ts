// Keep the real message and stack on the error page (SvelteKit would otherwise show only "Internal Error").
export const handleError = ({ error, message, status }: { error: unknown; message: string; status: number }): App.Error => {
  console.error(error);
  const e = error as { message?: string; stack?: string } | string;
  return { status, message: typeof e === 'string' ? e : (e?.message ?? message), detail: typeof e === 'string' ? undefined : e?.stack };
};
