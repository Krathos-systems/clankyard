# Plain HTTP: only the relay is on this network.
listener "tcp" {
  address     = "0.0.0.0:8200"
  tls_disable = true
}

storage "raft" {
  path = "/openbao/file"
}

api_addr     = "http://openbao:8200"
cluster_addr = "http://openbao:8201"

# Who read or wrote which secret, in `docker compose logs openbao`. The secrets themselves are in it only as hashes.
audit "file" "stdout" {
  options {
    file_path = "stdout"
  }
}

# Unseals itself after a reboot. The key is on this same host, so this does not protect against root here.
seal "static" {
  current_key_id = "1"
  current_key    = "file:///run/secrets/unseal-key"
}
