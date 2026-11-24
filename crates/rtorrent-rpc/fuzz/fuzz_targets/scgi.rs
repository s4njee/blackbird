#![no_main]
use libfuzzer_sys::fuzz_target;
use rtorrent_rpc::scgi;

fuzz_target!(|data: &[u8]| {
    let _ = scgi::decode_response(data);
    let _ = scgi::parse_request(data);
});
