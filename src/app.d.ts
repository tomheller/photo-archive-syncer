declare global {
  namespace App {
    interface Error {
      message: string;
      /** Stack of the underlying error, shown on the error page. */
      detail?: string;
    }
  }
}
export {};
