<include>
  <!-- Automatisch erzeugt aus der .env – nicht von Hand bearbeiten -->
  <X-PRE-PROCESS cmd="set" data="sbc_fqdn=${X_SBC_FQDN}"/>
  <X-PRE-PROCESS cmd="set" data="local_ip=${LOCAL_IP_VALUE}"/>
  <X-PRE-PROCESS cmd="set" data="public_ip=${PUBLIC_IP_VALUE}"/>
  <X-PRE-PROCESS cmd="set" data="teams_tls_port=${TEAMS_TLS_PORT}"/>
  <X-PRE-PROCESS cmd="set" data="pf_sip_port=${PF_SIP_PORT}"/>
  <X-PRE-PROCESS cmd="set" data="pf_tls_port=${PF_TLS_PORT}"/>
  <X-PRE-PROCESS cmd="set" data="rtp_start_port=${RTP_START_PORT}"/>
  <X-PRE-PROCESS cmd="set" data="rtp_end_port=${RTP_END_PORT}"/>
  <X-PRE-PROCESS cmd="set" data="pf_number_format=${PF_NUMBER_FORMAT}"/>
  <X-PRE-PROCESS cmd="set" data="default_country_code=${DEFAULT_COUNTRY_CODE}"/>
  <X-PRE-PROCESS cmd="set" data="tls_verify_policy=${TLS_VERIFY_POLICY}"/>
  <X-PRE-PROCESS cmd="set" data="log_level=${LOG_LEVEL}"/>
  <X-PRE-PROCESS cmd="set" data="max_sessions=${MAX_SESSIONS}"/>
  <X-PRE-PROCESS cmd="set" data="block_premium=${BLOCK_PREMIUM}"/>
  <X-PRE-PROCESS cmd="set" data="esl_password=${X_ESL_PASSWORD}"/>
</include>
