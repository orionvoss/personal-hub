export const isNetworkFailure = (error) => error?.code === "network" && !error.status;
