// A search scope that names a place; a glob (one with * ? [ or {) is a pattern.
export const scopeIsPath = (scope: string) => !/[*?[{]/.test(scope);
