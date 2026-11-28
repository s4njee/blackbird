/** ARIA boolean attributes take the strings "true" and "false". */
export const aria = (value: boolean): "true" | "false" => (value ? "true" : "false");
