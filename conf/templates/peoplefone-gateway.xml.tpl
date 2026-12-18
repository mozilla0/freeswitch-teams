<include>
  <!-- Automatisch erzeugt aus der .env – nicht von Hand bearbeiten -->
  <gateway name="peoplefone">
    <param name="username" value="${X_PF_USERNAME}"/>
    <param name="password" value="${X_PF_PASSWORD}"/>
    <param name="realm" value="${X_PF_REALM}"/>
    <param name="proxy" value="${X_PF_PROXY}"/>
    <param name="register" value="true"/>
    <param name="register-transport" value="${PF_TRANSPORT}"/>
    <param name="expire-seconds" value="600"/>
    <param name="retry-seconds" value="30"/>
    <!-- Zielnummer eingehender Anrufe aus dem To-Header übernehmen -->
    <param name="extension" value="auto_to_user"/>
    <param name="extension-in-contact" value="false"/>
    <param name="caller-id-in-from" value="${PF_CALLER_ID_IN_FROM}"/>
    <param name="ping" value="30"/>
  </gateway>
</include>
