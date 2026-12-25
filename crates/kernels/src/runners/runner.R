# kalq R kernel runner (needs packages: arrow, jsonlite). Same framing as the Python runner.
for (pkg in c("arrow", "jsonlite")) {
  if (!requireNamespace(pkg, quietly = TRUE)) {
    out <- file("/dev/stdout", "wb")
    msg <- charToRaw(sprintf('{"op":"ready","error":"R package %s is required; install.packages(\\"%s\\")"}', pkg, pkg))
    writeBin(c(writeBin(length(msg), raw(), size = 4, endian = "big"), msg), out); flush(out)
    quit(status = 1)
  }
}
inp <- file("stdin", "rb")
out <- file("/dev/stdout", "wb")
send <- function(obj) {
  msg <- charToRaw(jsonlite::toJSON(obj, auto_unbox = TRUE, null = "null", force = TRUE))
  writeBin(writeBin(length(msg), raw(), size = 4, endian = "big"), out)
  writeBin(msg, out); flush(out)
}
recv <- function() {
  h <- readBin(inp, "raw", 4)
  if (length(h) < 4) return(NULL)
  n <- readBin(h, "integer", size = 4, endian = "big")
  jsonlite::fromJSON(rawToChar(readBin(inp, "raw", n)), simplifyVector = FALSE)
}
kalq <- new.env()
kalq$tables <- list(); kalq$.outputs <- list(); kalq$.result <- NULL; kalq$.has <- FALSE
kalq$output <- function(name, df) kalq$.outputs[[name]] <- df
kalq$result <- function(v) { kalq$.result <- v; kalq$.has <- TRUE }
env <- globalenv()
assign("kalq", kalq, envir = env)
send(list(op = "ready", version = R.version.string))
run <- function(req) {
  kalq$tables <- list(); kalq$.outputs <- list(); kalq$.result <- NULL; kalq$.has <- FALSE
  for (t in req$inputs) kalq$tables[[t$name]] <- arrow::read_ipc_file(t$path, as_data_frame = TRUE)
  value <- NULL
  txt <- capture.output({
    res <- tryCatch({
      exprs <- parse(text = req$code, keep.source = FALSE)
      for (e in exprs) { w <- withVisible(eval(e, env)); value <- if (w$visible) w$value else NULL }
      NULL
    }, error = function(e) e)
  }, type = "output")
  stdout <- paste0(paste(txt, collapse = "\n"), if (length(txt)) "\n" else "")
  if (!is.null(res)) return(list(ok = FALSE, error = conditionMessage(res), traceback = paste(deparse(conditionCall(res)), collapse = " "), stdout = stdout))
  if (kalq$.has) value <- kalq$.result
  outputs <- list(); i <- 0
  for (nm in names(kalq$.outputs)) {
    p <- file.path(req$outdir, sprintf("out_%d.arrow", i)); i <- i + 1
    arrow::write_ipc_file(kalq$.outputs[[nm]], p)
    outputs[[length(outputs) + 1]] <- list(name = nm, path = p, format = "ipc")
  }
  v <- tryCatch(jsonlite::fromJSON(jsonlite::toJSON(value, auto_unbox = TRUE, force = TRUE), simplifyVector = FALSE), error = function(e) NULL)
  list(ok = TRUE, stdout = stdout, value = v, outputs = outputs)
}
repeat {
  req <- recv()
  if (is.null(req) || identical(req$op, "shutdown")) break
  if (identical(req$op, "ping")) { send(list(id = req$id, ok = TRUE)); next }
  resp <- tryCatch(run(req), error = function(e) list(ok = FALSE, error = conditionMessage(e), traceback = ""))
  resp$id <- req$id
  send(resp)
}
